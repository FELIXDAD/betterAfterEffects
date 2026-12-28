//! A page as it looks (§8–§11): what an Illustrator or PDF file shows as footage.
//! After Effects draws an .ai file by the PDF in it, and so does this: letters by
//! the outlines of the fonts in the file, clips in clips, soft masks, placed
//! pictures, tiling patterns, groups and their blending modes. `content.rs` reads
//! the same operators for layers that can be edited; that needs the texts and the
//! structure, this the look.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use bae_vector::kurbo::{self, Affine, BezPath, Point, Rect, Shape as _, Vec2};
use bae_vector::{
    BlendMode, Brush, ClipDraw, DrawItem, FillDraw, FillRule, ImageDraw, LayerDraw, LineCap,
    LineJoin, MaskBy, MaskDraw, MergeMode, Picture, StrokeDraw, StrokeStyle, VectorScene,
    operators,
};

use super::color::{ColorSpace, Function};
use super::content::{Interp, Source, Warnings, close, ensure_start, matrix};
use super::file::PdfFile;
use super::glyphs::{Face, Glyph};
use super::lexer::{Dict, Lexer, Obj, Stream, Token};
use super::{OcLayers, image, mesh};
use crate::error::Error;

/// A page that is drawn.
#[derive(Debug, Default)]
pub struct Page {
    pub size: [f64; 2],
    pub scene: VectorScene,
    /// The names of the file's layers, from the lowest up.
    pub layers: Vec<String>,
    /// What is in it and not in the drawing.
    pub lacks: BTreeSet<Lack>,
}

/// A page with each of the file's layers drawn alone.
#[derive(Debug, Default)]
pub struct Layers {
    /// Of the first page.
    pub size: [f64; 2],
    /// Where the first page's lower left corner is for [`Layer::area`].
    pub corner: [f64; 2],
    /// From the lowest up. None: the file has no layers.
    pub layers: Vec<Layer>,
    pub lacks: BTreeSet<Lack>,
}

/// One layer of a file.
#[derive(Debug, Default)]
pub struct Layer {
    pub name: String,
    /// Its eye is on in the file.
    pub visible: bool,
    /// On the first page, as if it were the only layer. Whether its eye is on does not count.
    pub scene: Arc<VectorScene>,
    /// The sides After Effects gives it for a size of its own
    /// ([`bae_model::art_layer::ArtLayer::area`]). `None`: there is nothing in it.
    pub area: Option<[f64; 4]>,
}

/// Something of a file that is not drawn.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Lack {
    /// Letters of this font, which is not in the file.
    Font(String),
    /// A picture kept in this way.
    Picture(String),
    /// A pattern of too many pieces.
    Pattern,
    /// The file has nothing but its own data (Create PDF Compatible File is off).
    Content,
}

/// As many times one form is in another.
const MAX_DEPTH: usize = 24;
/// Further from the page than anything in a file.
const BEYOND: f64 = 16_384.0;
/// The points of all the pieces of a pattern in one place together.
const MAX_TILED: usize = 2_000_000;

/// Draws the first page.
pub(crate) fn first_page(bytes: &[u8]) -> Result<Page, Error> {
    let mut pdf = PdfFile::open(bytes)?;
    pdf.footage = true;
    let sheet = Sheet::read(&pdf, 0)?;
    let (ctm, size) = sheet.upright();
    let mut warnings = Warnings::default();
    let on = vec![On::But(OcLayers::read(&pdf, &sheet.root).hidden)];
    let mut painter = Painter::new(&pdf, size, on, &mut warnings);
    let content = super::page_content(&pdf, &sheet.page, painter.read.warnings);
    if is_message(&pdf, &sheet.root, &sheet.page, &sheet.resources, &content) {
        painter.lacks.insert(Lack::Content);
    }
    let mut out = Lists::default();
    painter.run(&content, &sheet.resources, State::new(ctm), &mut out, 0);
    Ok(Page {
        size,
        scene: VectorScene {
            items: out.take(0).done(),
        },
        layers: super::layer_entries(&pdf, &sheet.root)
            .into_iter()
            .map(|entry| entry.name)
            .collect(),
        lacks: painter.lacks,
    })
}

/// Draws the layers of page `number` (0: the first, and in a file with fewer), all in one
/// go: each has only what is its own, and what is in no layer all of them have (AE 26.2.1).
pub(crate) fn layers(bytes: &[u8], number: usize) -> Result<Layers, Error> {
    let mut pdf = PdfFile::open(bytes)?;
    pdf.footage = true;
    let first = Sheet::read(&pdf, 0)?;
    let size = [first.area.width(), first.area.height()];
    let entries = super::layer_entries(&pdf, &first.root);
    if entries.is_empty() {
        return Ok(Layers {
            size,
            ..Layers::default()
        });
    }
    let other = match number {
        0 => None,
        n => Sheet::read(&pdf, n).ok(),
    };
    // (AE does not turn a page that is to be turned.) Another page than the first has its
    // middle where the first has its own.
    let sheet = other.as_ref().unwrap_or(&first);
    let middle = sheet.area.center() - first.area.center();
    let ctm = Affine::new([
        1.0,
        0.0,
        0.0,
        -1.0,
        -first.area.x0 - middle.x,
        first.area.y1 + middle.y,
    ]);
    let mut warnings = Warnings::default();
    let on = entries.iter().map(|e| On::Only(e.groups.clone()));
    let mut painter = Painter::new(&pdf, size, on.collect(), &mut warnings);
    painter.areas = vec![None; entries.len()];
    // One of its own size shows what is beyond the page, unless the file clips it (AE).
    painter.seen = painter.board.inflate(BEYOND, BEYOND);
    let content = super::page_content(&pdf, &sheet.page, painter.read.warnings);
    let mut out = Lists::default();
    painter.run(&content, &sheet.resources, State::new(ctm), &mut out, 0);
    let hidden = OcLayers::read(&pdf, &first.root).hidden;
    let to_page = Affine::new([1.0, 0.0, 0.0, -1.0, first.area.x0, first.area.y1]);
    let sides = |r: Rect| {
        let r = to_page.transform_rect_bbox(r);
        [r.x0, r.y0, r.x1, r.y1]
    };
    let layers = entries.into_iter().enumerate().map(|(i, entry)| Layer {
        name: entry.name,
        visible: !entry.groups.iter().any(|g| hidden.contains(g)),
        scene: Arc::new(VectorScene {
            items: out.take(i).done(),
        }),
        area: painter.areas[i].map(sides),
    });
    Ok(Layers {
        size,
        corner: [first.area.x0, first.area.y0],
        layers: layers.collect(),
        lacks: painter.lacks,
    })
}

/// A page of a file.
struct Sheet {
    root: Dict,
    page: Dict,
    resources: Dict,
    area: Rect,
    /// Quarter turns.
    turned: i64,
}

impl Sheet {
    fn read(pdf: &PdfFile<'_>, number: usize) -> Result<Self, Error> {
        let root = pdf
            .root()
            .ok_or_else(|| Error::Malformed("no document catalog".into()))?;
        let page = super::pages(pdf, &root).into_iter().nth(number);
        let page = page.ok_or_else(|| Error::Malformed("the PDF has no pages".into()))?;
        let turned = pdf.dict_get(&page, b"Rotate").as_i64().unwrap_or(0);
        let resources = pdf.dict_get(&page, b"Resources");
        Ok(Self {
            area: super::page_box(pdf, &page),
            turned: turned.rem_euclid(360) / 90,
            resources: resources.as_dict().cloned().unwrap_or_default(),
            root,
            page,
        })
    }

    /// To the board, turned as the page is to be, and the board's size.
    fn upright(&self) -> (Affine, [f64; 2]) {
        let area = self.area;
        let (w, h) = (area.width(), area.height());
        let upright = Affine::new([1.0, 0.0, 0.0, -1.0, -area.x0, area.y1]);
        let (to_board, size) = match self.turned {
            1 => (Affine::new([0.0, 1.0, -1.0, 0.0, h, 0.0]), [h, w]),
            2 => (Affine::new([-1.0, 0.0, 0.0, -1.0, w, h]), [w, h]),
            3 => (Affine::new([0.0, -1.0, 1.0, 0.0, 0.0, w]), [h, w]),
            _ => (Affine::IDENTITY, [w, h]),
        };
        (to_board * upright, size)
    }
}

/// Whether all there is to see is Illustrator's word that the file was saved without
/// PDF content: one text all over the page, without layers.
fn is_message(pdf: &PdfFile<'_>, root: &Dict, page: &Dict, resources: &Dict, text: &[u8]) -> bool {
    let own = pdf.dict_get(page, b"PieceInfo");
    let own = own
        .as_dict()
        .is_some_and(|d| d.get(b"Illustrator").is_some());
    let one = pdf.dict_get(resources, b"XObject");
    let one = one.as_dict().is_some_and(|d| d.0.len() == 1) && resources.0.len() == 1;
    if !own || !one || root.get(b"OCProperties").is_some() {
        return false;
    }
    let mut words = Lexer::new(text, 0);
    let (mut shown, mut more) = (0, false);
    while let Some(word) = words.token() {
        if let Token::Keyword(word) = word {
            match word.as_slice() {
                b"Do" => shown += 1,
                b"q" | b"Q" | b"cm" | b"re" | b"W" | b"n" | b"ri" | b"TL" => {}
                _ => more = true,
            }
        }
    }
    shown > 1 && !more
}

/// A clip, as it cuts the board.
struct Cut {
    draw: ClipDraw,
    bounds: Rect,
    /// It is a rectangle, upright.
    whole: bool,
}

impl Cut {
    fn new(path: BezPath, rule: FillRule) -> Rc<Self> {
        let bounds = path.bounding_box();
        let straight = path.elements().iter().all(|e| {
            use kurbo::PathEl::{ClosePath, LineTo, MoveTo};
            let on = |v: f64, a: f64, b: f64| (v - a).abs() < 1e-6 || (v - b).abs() < 1e-6;
            match e {
                MoveTo(p) | LineTo(p) => {
                    on(p.x, bounds.x0, bounds.x1) && on(p.y, bounds.y0, bounds.y1)
                }
                ClosePath => true,
                _ => false,
            }
        });
        let whole = straight && (path.area().abs() - bounds.area()).abs() < 1e-6 * bounds.area();
        let transform = Affine::IDENTITY;
        let draw = ClipDraw {
            path,
            transform,
            rule,
        };
        Rc::new(Self {
            draw,
            bounds,
            whole,
        })
    }
}

type Cuts = Vec<Rc<Cut>>;

/// What is drawn, in order. Neighbours that are cut by the same clips are cut
/// together.
#[derive(Default)]
struct List {
    items: Vec<DrawItem>,
    cuts: Cuts,
    within: Vec<DrawItem>,
    /// Something in it blends with what is below.
    blends: bool,
}

impl List {
    fn flush(&mut self) {
        let items = std::mem::take(&mut self.within);
        if !items.is_empty() {
            self.items.extend(cut(items, &self.cuts));
        }
    }

    /// `cuts`: those that cut it; `all`: and those it is within.
    fn push(&mut self, item: DrawItem, cuts: Cuts, all: &Cuts) {
        let has = |some: &Cuts, one: &Rc<Cut>| some.iter().any(|c| Rc::ptr_eq(c, one));
        let fits = cuts.iter().all(|c| has(&self.cuts, c)) && self.cuts.iter().all(|c| has(all, c));
        if !fits {
            self.flush();
            self.cuts = cuts;
        }
        self.within.push(item);
    }

    /// `items` as one, which blends with all that is below it: whatever cuts it is
    /// part of it.
    fn push_layer(&mut self, mut layer: LayerDraw, cuts: Cuts, all: &Cuts) {
        if layer.blend == BlendMode::Normal {
            return self.push(DrawItem::Layer(layer), cuts, all);
        }
        self.blends = true;
        self.flush();
        if let Some((first, rest)) = cuts.split_first() {
            layer.items = cut(layer.items, rest);
            layer.clip = Some(Box::new(first.draw.clone()));
        }
        self.items.push(DrawItem::Layer(layer));
    }

    fn done(mut self) -> Vec<DrawItem> {
        self.flush();
        self.items
    }
}

/// What is drawn of each of the drawings that are made at once ([`Painter::on`]), by their
/// number.
#[derive(Default)]
struct Lists(BTreeMap<usize, List>);

impl Lists {
    /// [`List::push`] in each of `drawings`.
    fn push(&mut self, drawings: &[usize], item: DrawItem, cuts: &Cuts, all: &Cuts) {
        if let Some((last, rest)) = drawings.split_last() {
            for i in rest {
                let list = self.0.entry(*i).or_default();
                list.push(item.clone(), cuts.clone(), all);
            }
            let list = self.0.entry(*last).or_default();
            list.push(item, cuts.clone(), all);
        }
    }

    /// [`List::push_layer`] in each of `drawings`.
    fn push_layer(&mut self, drawings: &[usize], layer: LayerDraw, cuts: &Cuts, all: &Cuts) {
        if let Some((last, rest)) = drawings.split_last() {
            for i in rest {
                let list = self.0.entry(*i).or_default();
                list.push_layer(layer.clone(), cuts.clone(), all);
            }
            let list = self.0.entry(*last).or_default();
            list.push_layer(layer, cuts.clone(), all);
        }
    }

    fn take(&mut self, drawing: usize) -> List {
        self.0.remove(&drawing).unwrap_or_default()
    }
}

/// The layers that are on in a drawing.
enum On {
    But(HashSet<u32>),
    Only(HashSet<u32>),
}

impl On {
    fn has(&self, layer: u32) -> bool {
        match self {
            Self::But(off) => !off.contains(&layer),
            Self::Only(on) => on.contains(&layer),
        }
    }
}

/// `items` with only what is in all of `cuts`.
fn cut(items: Vec<DrawItem>, cuts: &[Rc<Cut>]) -> Vec<DrawItem> {
    cuts.iter().rev().fold(items, |items, cut| {
        let mut layer = LayerDraw::new(1.0, BlendMode::Normal, items);
        layer.clip = Some(Box::new(cut.draw.clone()));
        vec![DrawItem::Layer(layer)]
    })
}

#[derive(Clone)]
struct State {
    /// To the board.
    ctm: Affine,
    fill: Source,
    stroke: Source,
    style: StrokeStyle,
    fill_alpha: f64,
    stroke_alpha: f64,
    blend: BlendMode,
    mask: Option<Rc<MaskDraw>>,
    cuts: Cuts,
    face: Option<Rc<Face>>,
    size: f64,
    /// Between all letters, and more at a space.
    apart: [f64; 2],
    stretch: f64,
    leading: f64,
    rise: f64,
    mode: i64,
}

impl State {
    fn new(ctm: Affine) -> Self {
        let black = Source::Color(Rc::new(ColorSpace::Gray), vec![0.0]);
        Self {
            ctm,
            fill: black.clone(),
            stroke: black,
            style: StrokeStyle {
                width: 1.0,
                miter_limit: 10.0,
                ..StrokeStyle::default()
            },
            fill_alpha: 1.0,
            stroke_alpha: 1.0,
            blend: BlendMode::Normal,
            mask: None,
            cuts: Vec::new(),
            face: None,
            size: 0.0,
            apart: [0.0; 2],
            stretch: 1.0,
            leading: 0.0,
            rise: 0.0,
            mode: 0,
        }
    }

    /// In a group what is around it counts for all of it.
    fn in_group(&self) -> Self {
        Self {
            fill_alpha: 1.0,
            stroke_alpha: 1.0,
            blend: BlendMode::Normal,
            mask: None,
            ..self.clone()
        }
    }
}

/// What a path or a letter is painted with.
#[derive(Clone, Copy)]
struct Paint {
    fill: Option<FillRule>,
    stroke: bool,
}

struct Painter<'a, 'f> {
    /// For colours, shadings and resources.
    read: Interp<'a, 'f>,
    board: Rect,
    /// What can show: the board, or all there is, as of layers of their own size.
    seen: Rect,
    /// The drawings that are made at once: which layers each has.
    on: Vec<On>,
    /// Those that have what is drawn now.
    showing: Vec<usize>,
    /// What each has in layers takes this room, as After Effects counts it. Empty: nobody asks.
    areas: Vec<Option<Rect>>,
    /// What is drawn now is in a layer.
    in_layer: bool,
    /// It is in something that counts as a whole.
    counted: bool,
    faces: HashMap<u32, Option<Rc<Face>>>,
    pictures: HashMap<u32, Option<Arc<Picture>>>,
    lacks: BTreeSet<Lack>,
}

impl<'a, 'f> Painter<'a, 'f> {
    fn new(
        pdf: &'a PdfFile<'f>,
        [w, h]: [f64; 2],
        on: Vec<On>,
        warnings: &'a mut Warnings,
    ) -> Self {
        let board = Rect::new(0.0, 0.0, w, h);
        Self {
            read: Interp::new(pdf, Affine::IDENTITY, board, warnings),
            board,
            seen: board,
            showing: (0..on.len()).collect(),
            on,
            areas: Vec::new(),
            in_layer: false,
            counted: false,
            faces: HashMap::new(),
            pictures: HashMap::new(),
            lacks: BTreeSet::new(),
        }
    }

    /// What `draw` draws, whatever layers it has: a pattern, a mask.
    fn apart(&mut self, draw: impl FnOnce(&mut Self, &mut Lists)) -> Vec<DrawItem> {
        let one = self.showing.first().copied().unwrap_or(0);
        let before = std::mem::replace(&mut self.showing, vec![one]);
        let counted = std::mem::replace(&mut self.counted, true);
        let mut lists = Lists::default();
        draw(self, &mut lists);
        (self.showing, self.counted) = (before, counted);
        lists.take(one).done()
    }

    /// Whether somebody asks how much room what is drawn now takes.
    fn counts(&self) -> bool {
        self.in_layer && !self.counted && !self.areas.is_empty()
    }

    /// Counts what is within `bounds`, and `more` around it, on the board.
    fn count(&mut self, bounds: Rect, more: f64) {
        let bounds = bounds.inflate(more, more);
        if !self.counts() || !bounds.is_finite() {
            return;
        }
        for i in &self.showing {
            let area = &mut self.areas[*i];
            *area = Some(area.map_or(bounds, |a| a.union(bounds)));
        }
    }

    /// Counts `path`, as After Effects does (26.2.1, measured): by its points and handles,
    /// a quarter of a point around a fill; around a stroke what it takes at a right angle for
    /// a rectangle, half of it for a line, and for any other half the miter limit.
    fn count_path(&mut self, path: &BezPath, paint: Paint, gs: &State) {
        if !self.counts() || (paint.fill.is_none() && !paint.stroke) {
            return;
        }
        let (mut points, mut corners, mut curved) = (Vec::new(), 0, false);
        for element in path.elements() {
            use kurbo::PathEl::{ClosePath, CurveTo, LineTo, MoveTo, QuadTo};
            match *element {
                MoveTo(p) | LineTo(p) => {
                    corners += 1;
                    points.push(gs.ctm * p);
                }
                QuadTo(a, p) => {
                    curved = true;
                    points.extend([a, p].map(|p| gs.ctm * p));
                }
                CurveTo(a, b, p) => {
                    curved = true;
                    points.extend([a, b, p].map(|p| gs.ctm * p));
                }
                ClosePath => {}
            }
        }
        let Some(first) = points.first() else { return };
        let bounds = points
            .iter()
            .fold(Rect::from_points(*first, *first), |r, p| r.union_pt(*p));
        let [a, b, c, d, ..] = gs.ctm.as_coeffs();
        let width = gs.style.width * a.hypot(b).max(c.hypot(d));
        let ends = matches!(path.elements().last(), Some(kurbo::PathEl::ClosePath));
        let reach = match (paint.stroke, curved, corners) {
            (false, ..) => 0.0,
            (_, false, 2) => width / 2.0,
            (_, false, 4) if ends && Cut::new(gs.ctm * path, FillRule::NonZero).whole => {
                width / std::f64::consts::SQRT_2
            }
            _ => width * gs.style.miter_limit / 4.0,
        };
        self.count(bounds, reach.max(0.25));
    }

    fn run(
        &mut self,
        content: &[u8],
        resources: &Dict,
        state: State,
        out: &mut Lists,
        depth: usize,
    ) {
        // Patterns are placed on the page (the form) whatever happened since.
        let base = state.ctm;
        let mut gs = state;
        let mut stack: Vec<State> = Vec::new();
        let mut path = BezPath::new();
        let mut current = Point::ZERO;
        let mut clip: Option<FillRule> = None;
        // Of each piece of marked content that is a layer's: what was around it.
        let mut marked: Vec<Option<(Vec<usize>, bool)>> = Vec::new();
        let around = (self.showing.clone(), self.in_layer);
        let (mut tm, mut line) = (Affine::IDENTITY, Affine::IDENTITY);
        // Letters that clip, until the text ends.
        let mut letters: Option<BezPath> = None;
        let mut words = Lexer::new(content, 0);
        let mut ops: Vec<Obj> = Vec::new();
        while let Some(word) = words.token() {
            let op = match word {
                Token::Keyword(k) if !matches!(k.as_slice(), b"true" | b"false" | b"null") => k,
                other => {
                    if ops.len() < 4096
                        && let Some(o) = words.object_from(other, 0)
                    {
                        ops.push(o);
                    }
                    continue;
                }
            };
            let n = |i: usize| ops.get(i).and_then(Obj::as_f64).unwrap_or(0.0);
            let name = || ops.first().and_then(Obj::as_name);
            let off = self.showing.is_empty();
            match op.as_slice() {
                b"q" if stack.len() < 512 => stack.push(gs.clone()),
                b"Q" => {
                    if let Some(s) = stack.pop() {
                        gs = s;
                    }
                }
                b"cm" if ops.len() >= 6 => gs.ctm *= Affine::new([0, 1, 2, 3, 4, 5].map(n)),
                b"w" => gs.style.width = n(0).max(0.0),
                b"J" => gs.style.cap = cap(n(0) as i64),
                b"j" => gs.style.join = join(n(0) as i64),
                b"M" => gs.style.miter_limit = n(0).max(1.0),
                b"d" => {
                    let dashes = ops.first().and_then(Obj::as_array).unwrap_or(&[]);
                    set_dashes(&mut gs.style, dashes.iter().filter_map(Obj::as_f64), n(1));
                }
                b"gs" => {
                    let state = name().map(|n| self.read.resource(resources, b"ExtGState", n));
                    if let Some(d) = state.as_ref().and_then(Obj::as_dict) {
                        self.set(d, &mut gs, depth);
                    }
                }
                b"m" => {
                    current = Point::new(n(0), n(1));
                    path.move_to(current);
                }
                b"l" => {
                    current = Point::new(n(0), n(1));
                    ensure_start(&mut path, current);
                    path.line_to(current);
                }
                b"c" | b"v" | b"y" => {
                    let [a, b, to] = match op[0] {
                        b'c' => [(0, 1), (2, 3), (4, 5)].map(|(x, y)| Point::new(n(x), n(y))),
                        b'v' => [current, Point::new(n(0), n(1)), Point::new(n(2), n(3))],
                        _ => [(0, 1), (2, 3), (2, 3)].map(|(x, y)| Point::new(n(x), n(y))),
                    };
                    ensure_start(&mut path, current);
                    path.curve_to(a, b, to);
                    current = to;
                }
                b"h" => close(&mut path),
                b"re" => {
                    let (x, y, w, h) = (n(0), n(1), n(2), n(3));
                    path.move_to((x, y));
                    path.line_to((x + w, y));
                    path.line_to((x + w, y + h));
                    path.line_to((x, y + h));
                    path.close_path();
                    current = Point::new(x, y);
                }
                b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"n" => {
                    if matches!(op.as_slice(), b"s" | b"b" | b"b*") {
                        close(&mut path);
                    }
                    let paint = Paint {
                        fill: match op.as_slice() {
                            b"f" | b"F" | b"B" | b"b" => Some(FillRule::NonZero),
                            b"f*" | b"B*" | b"b*" => Some(FillRule::EvenOdd),
                            _ => None,
                        },
                        stroke: matches!(op[0], b'S' | b's' | b'B' | b'b'),
                    };
                    if !off {
                        self.count_path(&path, paint, &gs);
                        self.paint(&path, paint, &gs, base, out, depth);
                    }
                    if let Some(rule) = clip.take() {
                        gs.cuts.push(Cut::new(gs.ctm * &path, rule));
                    }
                    path = BezPath::new();
                }
                b"W" => clip = Some(FillRule::NonZero),
                b"W*" => clip = Some(FillRule::EvenOdd),
                b"CS" | b"cs" => {
                    let space = match name() {
                        Some(n) => self.read.color_space(resources, n),
                        None => ColorSpace::Gray,
                    };
                    let source = match space {
                        ColorSpace::Pattern => Source::Pattern(Obj::Null, None),
                        space => {
                            let first = space.initial();
                            Source::Color(Rc::new(space), first)
                        }
                    };
                    *(if op == b"CS" {
                        &mut gs.stroke
                    } else {
                        &mut gs.fill
                    }) = source;
                }
                b"SC" | b"SCN" | b"sc" | b"scn" => {
                    let values: Vec<f64> = ops.iter().filter_map(Obj::as_f64).collect();
                    let target = match op[0] {
                        b'S' => &mut gs.stroke,
                        _ => &mut gs.fill,
                    };
                    match target {
                        Source::Color(_, c) => *c = values,
                        Source::Pattern(p, own) => {
                            if let Some(Obj::Name(name)) = ops.last() {
                                *p = self.read.resource(resources, b"Pattern", name);
                            }
                            // The colour of a pattern that has none, by how many values
                            // it has.
                            *own = match values.len() {
                                1 => Some(ColorSpace::Gray.to_rgb(&values)),
                                3 => Some(ColorSpace::Rgb.to_rgb(&values)),
                                4 => Some(ColorSpace::Inks.to_rgb(&values)),
                                _ => None,
                            };
                        }
                    }
                }
                b"G" | b"g" | b"RG" | b"rg" | b"K" | b"k" => {
                    let space = match op[0].to_ascii_uppercase() {
                        b'G' => ColorSpace::Gray,
                        b'R' => ColorSpace::Rgb,
                        _ => ColorSpace::Inks,
                    };
                    let values = (0..space.components()).map(n).collect();
                    let source = Source::Color(Rc::new(space), values);
                    let stroke = op[0].is_ascii_uppercase();
                    *(if stroke { &mut gs.stroke } else { &mut gs.fill }) = source;
                }
                b"sh" if !off => {
                    if let Some(n) = name() {
                        if let Some(shape) = gs.cuts.last() {
                            self.count(shape.bounds, 0.25);
                        }
                        let shading = self.read.resource(resources, b"Shading", n);
                        self.shade(&shading, &gs, out);
                    }
                }
                b"Do" if !off => {
                    if let Some(n) = name() {
                        let raw = self.read.raw_resource(resources, b"XObject", n);
                        self.object(&raw, resources, &gs, out, depth);
                    }
                }
                b"BI" => {
                    let image = inline_image(&mut words);
                    if !off {
                        self.count(unit(gs.ctm), 0.0);
                        self.image(&image, None, resources, &gs, out);
                    }
                }
                b"BDC" => {
                    let mut before = None;
                    if let (Some(b"OC"), Some(Obj::Name(n))) = (name(), ops.get(1)) {
                        before = Some((self.showing.clone(), self.in_layer));
                        let layer = self.read.raw_resource(resources, b"Properties", n);
                        self.enter(&layer);
                    }
                    marked.push(before);
                }
                b"BMC" => marked.push(None),
                b"EMC" => {
                    if let Some(before) = marked.pop().flatten() {
                        (self.showing, self.in_layer) = before;
                    }
                }
                b"BT" => (tm, line) = (Affine::IDENTITY, Affine::IDENTITY),
                b"ET" => {
                    if let Some(letters) = letters.take() {
                        gs.cuts.push(Cut::new(letters, FillRule::NonZero));
                    }
                }
                b"Tf" => {
                    gs.face = name().and_then(|n| self.face(resources, n));
                    gs.size = n(1);
                }
                b"Tc" => gs.apart[0] = n(0),
                b"Tw" => gs.apart[1] = n(0),
                b"Tz" => gs.stretch = n(0) / 100.0,
                b"TL" => gs.leading = n(0),
                b"Ts" => gs.rise = n(0),
                b"Tr" => gs.mode = n(0) as i64,
                b"Td" | b"TD" => {
                    if op == b"TD" {
                        gs.leading = -n(1);
                    }
                    line *= Affine::translate((n(0), n(1)));
                    tm = line;
                }
                b"Tm" if ops.len() >= 6 => {
                    line = Affine::new([0, 1, 2, 3, 4, 5].map(n));
                    tm = line;
                }
                b"T*" | b"'" | b"\"" => {
                    if op == b"\"" {
                        gs.apart = [n(1), n(0)];
                    }
                    line *= Affine::translate((0.0, -gs.leading));
                    tm = line;
                }
                _ => {}
            }
            if matches!(op.as_slice(), b"Tj" | b"TJ" | b"'" | b"\"") {
                let one = ops.last().cloned();
                let parts = match one {
                    Some(Obj::Array(parts)) => parts,
                    Some(s @ Obj::Str(_)) => vec![s],
                    _ => Vec::new(),
                };
                let text = Text {
                    parts: &parts,
                    resources,
                    off,
                };
                let clips = self.show(&text, &mut tm, &gs, base, out, depth);
                if let Some(clips) = clips {
                    letters.get_or_insert_default().extend(clips);
                }
            }
            ops.clear();
        }
        (self.showing, self.in_layer) = around;
    }

    /// What follows is of `layer` (an optional content group, or a condition on some): only
    /// the drawings that show it have it.
    fn enter(&mut self, layer: &Obj) {
        let mut showing = std::mem::take(&mut self.showing);
        showing.retain(|i| !self.is_off(layer, &self.on[*i]));
        self.showing = showing;
        self.in_layer = true;
    }

    fn face(&mut self, resources: &Dict, name: &[u8]) -> Option<Rc<Face>> {
        let raw = self.read.raw_resource(resources, b"Font", name);
        let load = || Face::load(self.read.pdf, &raw).map(Rc::new);
        match raw {
            Obj::Ref(n, _) => self.faces.entry(n).or_insert_with(load).clone(),
            _ => load(),
        }
    }

    /// Whether `layer` (an optional content group, or a condition on some) is off in the
    /// drawing that has `on`.
    fn is_off(&self, layer: &Obj, on: &On) -> bool {
        let pdf = self.read.pdf;
        let known = |o: &Obj| matches!(o, Obj::Ref(n, _) if !on.has(*n));
        let resolved = pdf.resolve(layer);
        let Some(d) = resolved.as_dict() else {
            return false;
        };
        if pdf.dict_get(d, b"Type").as_name() != Some(b"OCMD") {
            return known(layer);
        }
        let all: Vec<Obj> = match d.get(b"OCGs") {
            Some(one @ Obj::Ref(..)) => match pdf.resolve(one) {
                Obj::Array(a) => a,
                _ => vec![one.clone()],
            },
            Some(Obj::Array(a)) => a.clone(),
            _ => Vec::new(),
        };
        let off = all.iter().filter(|o| known(o)).count();
        let shows = match pdf.dict_get(d, b"P").as_name() {
            Some(b"AllOn") => off == 0,
            Some(b"AnyOff") => off > 0,
            Some(b"AllOff") => off == all.len(),
            _ => off < all.len(),
        };
        !all.is_empty() && !shows
    }

    /// `gs`: an ExtGState.
    fn set(&mut self, d: &Dict, gs: &mut State, depth: usize) {
        let pdf = self.read.pdf;
        let number = |key: &[u8]| pdf.dict_get(d, key).as_f64();
        if let Some(v) = number(b"LW") {
            gs.style.width = v.max(0.0);
        }
        if let Some(v) = number(b"LC") {
            gs.style.cap = cap(v as i64);
        }
        if let Some(v) = number(b"LJ") {
            gs.style.join = join(v as i64);
        }
        if let Some(v) = number(b"ML") {
            gs.style.miter_limit = v.max(1.0);
        }
        if let Obj::Array(a) = pdf.dict_get(d, b"D")
            && let Some(Obj::Array(dashes)) = a.first().map(|o| pdf.resolve(o))
        {
            let start = a.get(1).and_then(Obj::as_f64).unwrap_or(0.0);
            set_dashes(&mut gs.style, dashes.iter().filter_map(Obj::as_f64), start);
        }
        if let Some(v) = number(b"CA") {
            gs.stroke_alpha = v.clamp(0.0, 1.0);
        }
        if let Some(v) = number(b"ca") {
            gs.fill_alpha = v.clamp(0.0, 1.0);
        }
        match pdf.dict_get(d, b"BM") {
            Obj::Name(n) => gs.blend = self.read.blend(&n),
            Obj::Array(a) => {
                if let Some(n) = a.first().and_then(Obj::as_name) {
                    gs.blend = self.read.blend(n);
                }
            }
            _ => {}
        }
        match pdf.dict_get(d, b"SMask") {
            Obj::Null => {}
            Obj::Dict(mask) => gs.mask = self.mask(&mask, gs, depth).map(Rc::new),
            _ => gs.mask = None,
        }
        if let Obj::Array(a) = pdf.dict_get(d, b"Font")
            && let [font, size] = a.as_slice()
        {
            gs.face = Face::load(pdf, font).map(Rc::new);
            gs.size = size.as_f64().unwrap_or(gs.size);
        }
    }

    fn mask(&mut self, mask: &Dict, gs: &State, depth: usize) -> Option<MaskDraw> {
        if depth >= MAX_DEPTH {
            return None;
        }
        let pdf = self.read.pdf;
        let form = pdf.dict_get(mask, b"G");
        let group = pdf.dict_get(form.as_dict()?, b"Group");
        let state = State::new(gs.ctm);
        let mut items = self.apart(|painter, lists| {
            painter.form(&form, &Dict::default(), &state, lists, depth + 1);
        });
        let function = match pdf.dict_get(mask, b"TR") {
            f @ (Obj::Dict(_) | Obj::Stream(_)) => {
                Function::parse(pdf, &f, &mut self.read.warnings.0)
            }
            _ => None,
        };
        let inverted = function.is_some_and(|f| {
            let at = |v: f64| f.eval(&[v]).first().copied().unwrap_or(v);
            at(0.0) > at(1.0)
        });
        if pdf.dict_get(mask, b"S").as_name() == Some(b"Alpha") {
            let by = MaskBy::Alpha;
            return Some(MaskDraw {
                items,
                by,
                inverted,
            });
        }
        // What is below the group, where that is not black.
        if let Obj::Array(color) = pdf.dict_get(mask, b"BC") {
            let space = group.as_dict().map(|g| pdf.dict_get(g, b"CS"));
            let space = space.unwrap_or(Obj::Name(b"DeviceGray".to_vec()));
            let space = ColorSpace::parse(pdf, &space, &mut self.read.warnings.0);
            let color: Vec<f64> = color.iter().filter_map(Obj::as_f64).collect();
            let [r, g, b] = space.to_rgb(&color).map(|v| v as f32);
            if color.len() == space.components() && r + g + b > 0.0 {
                let all = self.board.inflate(self.board.width(), self.board.height());
                let all = all.union(self.seen);
                items.insert(
                    0,
                    filled(all.to_path(0.1), FillRule::NonZero, [r, g, b, 1.0]),
                );
            }
        }
        Some(MaskDraw::light(items, inverted))
    }

    /// The clips that cut something within `bounds`.
    fn cuts(&self, cuts: &Cuts, bounds: Rect) -> Cuts {
        let seen = bounds.intersect(self.seen);
        let cuts_it = |c: &&Rc<Cut>| {
            let r = c.bounds.inflate(1e-3, 1e-3);
            !c.whole || !(r.contains_rect(bounds) || r.contains_rect(seen))
        };
        cuts.iter().filter(cuts_it).cloned().collect()
    }

    /// Adds what is painted within `bounds` with the group's state around it.
    /// `alpha`: of all of it.
    fn add(&self, mut items: Vec<DrawItem>, bounds: Rect, alpha: f64, gs: &State, out: &mut Lists) {
        if items.is_empty() || alpha <= 0.0 {
            return;
        }
        let cuts = self.cuts(&gs.cuts, bounds);
        if cuts
            .iter()
            .any(|c| c.bounds.intersect(bounds).is_zero_area())
            && bounds.area() > 0.0
        {
            return;
        }
        let mut mask = gs.mask.clone();
        if let (Some(m), [one]) = (&mask, items.as_mut_slice())
            && seen_through(one, m, bounds)
        {
            mask = None;
        }
        if gs.blend == BlendMode::Normal && mask.is_none() && (alpha >= 1.0 || items.len() == 1) {
            for mut item in items {
                if alpha < 1.0 {
                    fade(&mut item, alpha as f32);
                }
                out.push(&self.showing, item, &cuts, &gs.cuts);
            }
            return;
        }
        let mut layer = LayerDraw::new(alpha as f32, gs.blend, items);
        layer.mask = mask.map(|m| Box::new((*m).clone()));
        out.push_layer(&self.showing, layer, &cuts, &gs.cuts);
    }

    /// Paints `path`, in the user's space.
    fn paint(
        &mut self,
        path: &BezPath,
        paint: Paint,
        gs: &State,
        base: Affine,
        out: &mut Lists,
        depth: usize,
    ) {
        if path.elements().len() < 2 || (paint.fill.is_none() && !paint.stroke) {
            return;
        }
        let mut items = Vec::new();
        let mut bounds: Option<Rect> = None;
        let mut within = |r: Rect| bounds = Some(bounds.map_or(r, |b| b.union(r)));
        // Both are one: the stroke does not show the fill below it.
        let both = paint.fill.is_some() && paint.stroke;
        let alpha = match (both, gs.fill_alpha == gs.stroke_alpha) {
            (true, true) => gs.fill_alpha,
            _ => 1.0,
        };
        if let Some(rule) = paint.fill {
            let path = gs.ctm * path;
            let area = path.bounding_box();
            within(area);
            let at = items.len();
            match &gs.fill {
                Source::Pattern(p, own) => {
                    self.pattern(p, *own, path, rule, base, &mut items, depth);
                }
                source => items.push(filled(path, rule, solid(source))),
            }
            let k = if alpha < 1.0 { 1.0 } else { gs.fill_alpha };
            items[at..].iter_mut().for_each(|i| fade(i, k as f32));
        }
        if paint.stroke {
            let mut style = gs.style.clone();
            let [a, b, c, d, ..] = gs.ctm.as_coeffs();
            let scale = a.hypot(b).max(c.hypot(d));
            if style.width == 0.0 {
                // As thin as there is.
                style.width = 1.0 / scale.max(1e-9);
            }
            let reach = style.outset() * scale;
            within((gs.ctm * path).bounding_box().inflate(reach, reach));
            let at = items.len();
            match &gs.stroke {
                Source::Pattern(p, own) => {
                    let options = kurbo::StrokeOpts::default();
                    let elements = path.elements().iter().copied();
                    let fine = 0.05 / scale.max(1e-9);
                    let outline = kurbo::stroke(elements, &style.to_kurbo(), &options, fine);
                    let outline = gs.ctm * outline;
                    let rule = FillRule::NonZero;
                    self.pattern(p, *own, outline, rule, base, &mut items, depth);
                }
                source => items.push(DrawItem::Stroke(StrokeDraw {
                    path: path.clone(),
                    transform: gs.ctm,
                    style,
                    brush: Brush::Solid(solid(source)),
                    opacity: 1.0,
                    outline: None,
                })),
            }
            let k = if alpha < 1.0 { 1.0 } else { gs.stroke_alpha };
            items[at..].iter_mut().for_each(|i| fade(i, k as f32));
        }
        if let Some(bounds) = bounds {
            self.add(items, bounds, alpha, gs, out);
        }
    }

    /// Fills `shape` (on the board) with a pattern. `own`: the colour of one that has none.
    #[allow(clippy::too_many_arguments)]
    fn pattern(
        &mut self,
        pattern: &Obj,
        own: Option<[f64; 3]>,
        shape: BezPath,
        rule: FillRule,
        base: Affine,
        out: &mut Vec<DrawItem>,
        depth: usize,
    ) {
        let pdf = self.read.pdf;
        let pattern = pdf.resolve(pattern);
        let Some(d) = pattern.as_dict() else { return };
        let to_board = base * matrix(&pdf.dict_get(d, b"Matrix")).unwrap_or_default();
        if pdf.dict_get(d, b"PatternType").as_i64() == Some(2) {
            let shading = pdf.dict_get(d, b"Shading");
            let bounds = shape.bounding_box();
            let Some(shade) = self.shading(&shading, to_board, bounds) else {
                return;
            };
            match shade {
                Shade::Brush(brush, None) => out.push(DrawItem::Fill(FillDraw {
                    path: shape,
                    transform: Affine::IDENTITY,
                    rule,
                    brush,
                    opacity: 1.0,
                })),
                Shade::Brush(brush, Some(cut)) => {
                    let area = filled_with(bounds, brush);
                    out.extend(self::cut(vec![area], &[Cut::new(shape, rule), cut]));
                }
                Shade::Picture(image) => {
                    out.extend(cut(vec![*image], &[Cut::new(shape, rule)]));
                }
            }
            return;
        }
        if depth >= MAX_DEPTH || to_board.determinant().abs() < 1e-12 {
            return;
        }
        let Ok(content) = pdf.stream_data(&pattern) else {
            return;
        };
        let resources = pdf.dict_get(d, b"Resources");
        let resources = resources.as_dict().cloned().unwrap_or_default();
        let Some(piece) = rect(&pdf.dict_get(d, b"BBox")) else {
            return;
        };
        let step = |key: &[u8], size: f64| {
            let step = pdf.dict_get(d, key).as_f64().map_or(size, f64::abs);
            if step > 0.0 { step } else { size }
        };
        let steps = [
            step(b"XStep", piece.width()),
            step(b"YStep", piece.height()),
        ];
        if steps.iter().any(|s| *s <= 0.0) {
            return;
        }
        let mut state = State::new(to_board);
        if pdf.dict_get(d, b"PaintType").as_i64() == Some(2)
            && let Some(own) = own
        {
            state.fill = Source::Color(Rc::new(ColorSpace::Rgb), own.to_vec());
            state.stroke = state.fill.clone();
        }
        let mut items = self.apart(|painter, lists| {
            painter.run(&content, &resources, state, lists, depth + 1);
        });
        // What goes beyond the piece is not in it.
        for item in &mut items {
            within(item, piece, to_board);
        }
        let seen = shape.bounding_box().intersect(self.seen.inflate(1.0, 1.0));
        if items.is_empty() || seen.is_zero_area() {
            return;
        }
        let seen = to_board.inverse().transform_rect_bbox(seen);
        let range = |a: f64, b: f64, low: f64, high: f64, step: f64| {
            let (first, last) = (((a - high) / step).floor(), ((b - low) / step).ceil());
            // (More than there can be is still too many.)
            let most = MAX_TILED as f64;
            (
                first.clamp(-most, most) as i64,
                last.clamp(-most, most) as i64,
            )
        };
        let across = range(seen.x0, seen.x1, piece.x0, piece.x1, steps[0]);
        let down = range(seen.y0, seen.y1, piece.y0, piece.y1, steps[1]);
        let count = |(a, b): (i64, i64)| (b - a + 1).max(0) as usize;
        let points: usize = items.iter().map(points).sum();
        let all = count(across).saturating_mul(count(down));
        if all.saturating_mul(points.max(1)) > MAX_TILED {
            self.lacks.insert(Lack::Pattern);
            return;
        }
        let [a, b, c, d, ..] = to_board.as_coeffs();
        let place = |i: i64, j: i64| {
            let (x, y) = (i as f64 * steps[0], j as f64 * steps[1]);
            Vec2::new(a * x + c * y, b * x + d * y)
        };
        let places: Vec<Vec2> = (down.0..=down.1)
            .flat_map(|j| (across.0..=across.1).map(move |i| (i, j)))
            .map(|(i, j)| place(i, j))
            .collect();
        let mut tiled = Vec::new();
        // Pieces beside each other can be one path. (Lapping ones are drawn in turn.)
        let lap = piece.width() > steps[0] * 1.001 || piece.height() > steps[1] * 1.001;
        if lap {
            for place in &places {
                let mut one = VectorScene {
                    items: items.clone(),
                };
                one.transform(Affine::translate(*place));
                tiled.extend(one.items);
            }
        } else {
            tiled.extend(items.iter().flat_map(|i| repeated(i, &places)));
        }
        out.extend(cut(tiled, &[Cut::new(shape, rule)]));
    }

    /// `sh`: a shading over all that the clips leave.
    fn shade(&mut self, shading: &Obj, gs: &State, out: &mut Lists) {
        let mut gs = gs.clone();
        let seen = |cuts: &Cuts| {
            let all = if cuts.is_empty() {
                self.board
            } else {
                self.seen
            };
            cuts.iter()
                .fold(all.inflate(1.0, 1.0), |r, c| r.intersect(c.bounds))
        };
        let area = seen(&gs.cuts);
        if area.is_zero_area() {
            return;
        }
        let Some(shade) = self.shading(shading, gs.ctm, area) else {
            return;
        };
        let mut bounds = area;
        let item = match shade {
            Shade::Picture(image) => *image,
            Shade::Brush(brush, more) => {
                gs.cuts.extend(more);
                // Illustrator clips to the path and shades that: it is a path with a gradient.
                match gs.cuts.pop() {
                    Some(shape) => {
                        bounds = shape.bounds;
                        DrawItem::Fill(FillDraw {
                            path: shape.draw.path.clone(),
                            transform: Affine::IDENTITY,
                            rule: shape.draw.rule,
                            brush,
                            opacity: 1.0,
                        })
                    }
                    None => filled_with(area, brush),
                }
            }
        };
        self.add(vec![item], bounds, gs.fill_alpha, &gs, out);
    }

    /// `within`: the part of the board that shows.
    fn shading(&mut self, shading: &Obj, to_board: Affine, within: Rect) -> Option<Shade> {
        let pdf = self.read.pdf;
        let shading = pdf.resolve(shading);
        let d = shading.as_dict()?;
        let kind = pdf.dict_get(d, b"ShadingType").as_i64().unwrap_or(0);
        if !matches!(kind, 2 | 3) {
            let warnings = &mut self.read.warnings.0;
            let drawn = mesh::draw(pdf, &shading, kind, to_board, within, warnings)?;
            let picture = Picture::new(drawn.size, drawn.pixels, true)?;
            return Some(Shade::Picture(Box::new(DrawItem::Image(ImageDraw {
                picture: Arc::new(picture),
                transform: drawn.to_board,
                opacity: 1.0,
            }))));
        }
        let brush = self.read.shading_brush(&shading, to_board)?;
        let extend = match pdf.dict_get(d, b"Extend") {
            Obj::Array(a) => [0, 1].map(|i| a.get(i) == Some(&Obj::Bool(true))),
            _ => [false; 2],
        };
        let coords = match pdf.dict_get(d, b"Coords") {
            Obj::Array(a) => a.iter().filter_map(|v| pdf.resolve(v).as_f64()).collect(),
            _ => Vec::new(),
        };
        let more = match (kind, coords.as_slice(), extend) {
            (_, _, [true, true]) => None,
            (2, [x0, y0, x1, y1], _) => {
                let (from, to) = (Point::new(*x0, *y0), Point::new(*x1, *y1));
                let along = to - from;
                if along.hypot() < 1e-9 {
                    return None;
                }
                let far = 1e5 / along.hypot();
                let from = if extend[0] { from - along * far } else { from };
                let to = if extend[1] { to + along * far } else { to };
                let side = Vec2::new(-along.y, along.x) * far;
                let mut path = BezPath::new();
                path.move_to(from + side);
                for corner in [to + side, to - side, from - side] {
                    path.line_to(corner);
                }
                path.close_path();
                Some(Cut::new(to_board * path, FillRule::NonZero))
            }
            // The larger circle, where nothing goes beyond that.
            (3, [x0, y0, r0, x1, y1, r1], _) => {
                let (at, r, on) = match r1 >= r0 {
                    true => ((*x1, *y1), *r1, extend[1]),
                    false => ((*x0, *y0), *r0, extend[0]),
                };
                let circle = kurbo::Circle::new(at, r).to_path(1e-3 * r.max(1e-3));
                (!on).then(|| Cut::new(to_board * circle, FillRule::NonZero))
            }
            _ => None,
        };
        Some(Shade::Brush(brush, more))
    }

    /// `Do`.
    fn object(&mut self, raw: &Obj, resources: &Dict, gs: &State, out: &mut Lists, depth: usize) {
        let pdf = self.read.pdf;
        let object = pdf.resolve(raw);
        let Some(d) = object.as_dict() else { return };
        let around = (self.showing.clone(), self.in_layer);
        if let Some(layer) = d.get(b"OC") {
            self.enter(layer);
        }
        if self.showing.is_empty() {
            (self.showing, self.in_layer) = around;
            return;
        }
        match pdf.dict_get(d, b"Subtype").as_name() {
            Some(b"Form") if depth < MAX_DEPTH => {
                let counts = self.counts();
                if let (true, Some(edge)) = (counts, rect(&pdf.dict_get(d, b"BBox"))) {
                    let to_user = matrix(&pdf.dict_get(d, b"Matrix")).unwrap_or_default();
                    self.count((gs.ctm * to_user).transform_rect_bbox(edge), 0.0);
                }
                let counted = self.counted;
                self.counted |= counts;
                self.form(&object, resources, gs, out, depth);
                self.counted = counted;
            }
            Some(b"Image") => {
                self.count(unit(gs.ctm), 0.0);
                let number = match raw {
                    Obj::Ref(n, _) => Some(*n),
                    _ => None,
                };
                self.image(&object, number, resources, gs, out);
            }
            _ => {}
        }
        (self.showing, self.in_layer) = around;
    }

    fn form(&mut self, form: &Obj, resources: &Dict, gs: &State, out: &mut Lists, depth: usize) {
        let pdf = self.read.pdf;
        let Some(d) = form.as_dict() else { return };
        let Ok(content) = pdf.stream_data(form) else {
            return;
        };
        let own = pdf.dict_get(d, b"Resources");
        let resources = own.as_dict().unwrap_or(resources);
        let to_user = matrix(&pdf.dict_get(d, b"Matrix")).unwrap_or_default();
        let ctm = gs.ctm * to_user;
        let edge = rect(&pdf.dict_get(d, b"BBox"));
        let edge = edge.map(|r| Cut::new(ctm * r.to_path(0.1), FillRule::NonZero));
        let group = pdf.dict_get(d, b"Group");
        let group = group
            .as_dict()
            .filter(|g| pdf.dict_get(g, b"S").as_name() == Some(b"Transparency"));
        let Some(group) = group else {
            let mut inner = gs.clone();
            inner.ctm = ctm;
            inner.cuts.extend(edge);
            return self.run(&content, resources, inner, out, depth + 1);
        };
        let plain = gs.blend == BlendMode::Normal && gs.mask.is_none() && gs.fill_alpha >= 1.0;
        let isolated = pdf.dict_get(group, b"I") == Obj::Bool(true);
        let mut inner = gs.in_group();
        inner.ctm = ctm;
        if plain && !isolated {
            inner.cuts.extend(edge);
            return self.run(&content, resources, inner, out, depth + 1);
        }
        inner.cuts = edge.into_iter().collect();
        let mut lists = Lists::default();
        self.run(&content, resources, inner, &mut lists, depth + 1);
        let around = self.showing.clone();
        for (drawing, list) in lists.0 {
            let blends = list.blends;
            let items = list.done();
            let scene = VectorScene { items };
            let Some(bounds) = scene.bounds(true) else {
                continue;
            };
            let items = scene.items;
            self.showing = vec![drawing];
            if plain && !blends {
                // Nothing in it could tell.
                self.add(items, bounds, 1.0, gs, out);
                continue;
            }
            let mut layer = LayerDraw::new(gs.fill_alpha as f32, gs.blend, items);
            layer.mask = gs.mask.as_ref().map(|m| Box::new((**m).clone()));
            let cuts = self.cuts(&gs.cuts, bounds);
            out.push_layer(&self.showing, layer, &cuts, &gs.cuts);
        }
        self.showing = around;
    }

    /// `number`: of the object, to read it once.
    fn image(
        &mut self,
        object: &Obj,
        number: Option<u32>,
        resources: &Dict,
        gs: &State,
        out: &mut Lists,
    ) {
        let pdf = self.read.pdf;
        let Some(d) = object.as_dict() else { return };
        let stencil = pdf.dict_get(d, b"ImageMask") == Obj::Bool(true);
        let known = number.filter(|_| !stencil);
        let picture = match known.and_then(|n| self.pictures.get(&n)) {
            Some(known) => known.clone(),
            None => {
                let fill = match &gs.fill {
                    Source::Pattern(_, own) => own.map_or([0.5, 0.5, 0.5, 1.0], opaque),
                    source => solid(source),
                };
                let fill = fill.map(|v| (v * 255.0).round() as u8);
                let read = &mut self.read;
                let mut space = |o: &Obj| match o {
                    Obj::Name(n) => read.color_space(resources, n),
                    other => ColorSpace::parse(pdf, other, &mut read.warnings.0),
                };
                let picture = match image::read(pdf, object, &mut space, fill) {
                    Ok(i) => {
                        let size = i.size.map(|v| v as u32);
                        Picture::new(size, i.pixels, i.smooth).map(Arc::new)
                    }
                    Err(why) => {
                        self.lacks.insert(Lack::Picture(why));
                        None
                    }
                };
                if let Some(n) = known {
                    self.pictures.insert(n, picture.clone());
                }
                picture
            }
        };
        let Some(picture) = picture else { return };
        // It is on the square from 0 to 1, its first row at the top.
        let [w, h] = picture.size().map(f64::from);
        let transform = gs.ctm * Affine::new([1.0 / w, 0.0, 0.0, -1.0 / h, 0.0, 1.0]);
        let bounds = transform.transform_rect_bbox(Rect::new(0.0, 0.0, w, h));
        // Its own mask is in place of the one around it.
        let mut gs = gs.clone();
        if pdf.dict_get(d, b"SMask") != Obj::Null {
            gs.mask = None;
        }
        let image = DrawItem::Image(ImageDraw {
            picture,
            transform,
            opacity: 1.0,
        });
        self.add(vec![image], bounds, gs.fill_alpha, &gs, out);
    }

    /// Shows a text and moves `tm` to its end. What is returned clips.
    fn show(
        &mut self,
        text: &Text<'_>,
        tm: &mut Affine,
        gs: &State,
        base: Affine,
        out: &mut Lists,
        depth: usize,
    ) -> Option<BezPath> {
        let face = gs.face.clone()?;
        if !face.is_there() && gs.mode != 3 && !text.off {
            self.lacks.insert(Lack::Font(face.name.clone()));
        }
        let down = face.vertical.is_some();
        let step = |by: f64, tm: &mut Affine| {
            let by = if down {
                (0.0, by)
            } else {
                (by * gs.stretch, 0.0)
            };
            *tm *= Affine::translate(by);
        };
        let mut letters = BezPath::new();
        let from = *tm;
        let counted = std::mem::replace(&mut self.counted, true);
        for part in text.parts {
            let bytes = match part {
                Obj::Str(bytes) => bytes,
                other => {
                    let by = other.as_f64().unwrap_or(0.0);
                    step(-by / 1000.0 * gs.size, tm);
                    continue;
                }
            };
            for letter in face.show(bytes) {
                let size = Affine::new([gs.size * gs.stretch, 0.0, 0.0, gs.size, 0.0, gs.rise]);
                let [x, y] = letter.origin;
                let at = *tm * size * Affine::translate((-x, -y));
                match &letter.glyph {
                    Glyph::Outline(outline) => letters.extend(at * (**outline).clone()),
                    Glyph::Drawing(drawing) if !text.off && depth < MAX_DEPTH => {
                        let mut inner = gs.clone();
                        inner.ctm = gs.ctm * at * drawing.to_text;
                        let resources = drawing.resources.as_ref().unwrap_or(text.resources);
                        self.run(&drawing.content, resources, inner, out, depth + 1);
                    }
                    _ => {}
                }
                let more = gs.apart[0] + if letter.space { gs.apart[1] } else { 0.0 };
                step(letter.advance * gs.size + more, tm);
            }
        }
        self.counted = counted;
        if !text.off && self.counts() {
            let end = from.inverse() * *tm * Point::ZERO;
            let [low, high] = face.reach.map(|v| v * gs.size + gs.rise);
            let line = match down {
                true => Rect::new(-gs.size / 2.0, end.y, gs.size / 2.0, 0.0),
                false => Rect::new(0.0, low, end.x, high),
            };
            self.count((gs.ctm * from).transform_rect_bbox(line.abs()), 0.0);
        }
        if !text.off && !letters.is_empty() {
            let paint = Paint {
                fill: matches!(gs.mode, 0 | 2 | 4 | 6).then_some(FillRule::NonZero),
                stroke: matches!(gs.mode, 1 | 2 | 5 | 6),
            };
            self.paint(&letters, paint, gs, base, out, depth);
        }
        (gs.mode >= 4).then(|| gs.ctm * letters)
    }
}

/// What `Tj` and `TJ` show.
struct Text<'t> {
    parts: &'t [Obj],
    resources: &'t Dict,
    /// It only takes its room.
    off: bool,
}

enum Shade {
    /// With what else cuts it.
    Brush(Brush, Option<Rc<Cut>>),
    Picture(Box<DrawItem>),
}

/// Whether `mask` is now in the paint of `item`: Illustrator has the opacity of a
/// gradient as a grey gradient of the same extent, which is one gradient here.
fn seen_through(item: &mut DrawItem, mask: &MaskDraw, bounds: Rect) -> bool {
    let (DrawItem::Fill(FillDraw { brush, opacity, .. }), [DrawItem::Fill(m)]) =
        (item, mask.items.as_slice())
    else {
        return false;
    };
    let whole = Cut::new(m.transform * m.path.clone(), m.rule);
    let all = whole.whole && whole.bounds.inflate(0.01, 0.01).contains_rect(bounds);
    if !all || mask.inverted || mask.by != MaskBy::Light || m.opacity < 1.0 {
        return false;
    }
    let light = |c: [f32; 4]| c[1] * c[3];
    match (
        super::content::seen_through(brush, &m.brush, light),
        &m.brush,
    ) {
        (Some(new), _) => {
            *brush = new;
            true
        }
        (None, Brush::Solid(c)) => {
            *opacity *= light(*c);
            true
        }
        _ => false,
    }
}

fn fade(item: &mut DrawItem, k: f32) {
    match item {
        DrawItem::Fill(f) => f.opacity *= k,
        DrawItem::Stroke(s) => s.opacity *= k,
        DrawItem::Image(i) => i.opacity *= k,
        DrawItem::Layer(l) => l.opacity *= k,
    }
}

/// Where a picture is on the board.
fn unit(ctm: Affine) -> Rect {
    ctm.transform_rect_bbox(Rect::new(0.0, 0.0, 1.0, 1.0))
}

/// How many points there are to draw.
fn points(item: &DrawItem) -> usize {
    match item {
        DrawItem::Fill(f) => f.path.elements().len(),
        DrawItem::Stroke(s) => s.path.elements().len(),
        DrawItem::Image(_) => 1,
        DrawItem::Layer(l) => 4 + l.items.iter().map(points).sum::<usize>(),
    }
}

/// `item` without what of it is not in `piece`, on the board by `to_board`. A path is
/// cut itself: pieces that are one path have no seams.
fn within(item: &mut DrawItem, piece: Rect, to_board: Affine) {
    let back = to_board.inverse();
    let fits = |r: Rect| {
        piece
            .inflate(1e-3, 1e-3)
            .contains_rect(back.transform_rect_bbox(r))
    };
    let edge = to_board * piece.to_path(0.1);
    let path = match item {
        DrawItem::Fill(f) if f.rule == FillRule::NonZero => Some(f.transform * &f.path),
        DrawItem::Stroke(s) if matches!(s.brush, Brush::Solid(_)) => {
            let options = kurbo::StrokeOpts::default();
            let elements = s.path.elements().iter().copied();
            let line = kurbo::stroke(elements, &s.style.to_kurbo(), &options, 0.01);
            Some(s.transform * line)
        }
        _ => None,
    };
    let bounds = match &path {
        Some(path) => Some(path.bounding_box()),
        None => {
            let one = VectorScene {
                items: vec![item.clone()],
            };
            one.bounds(true)
        }
    };
    if bounds.is_none_or(fits) {
        return;
    }
    let (brush, opacity) = match item {
        DrawItem::Fill(f) if f.transform == Affine::IDENTITY => (f.brush.clone(), f.opacity),
        DrawItem::Stroke(s) => (s.brush.clone(), s.opacity),
        _ => (Brush::Solid([0.0; 4]), 0.0),
    };
    if let (Some(path), true) = (path, opacity > 0.0) {
        *item = DrawItem::Fill(FillDraw {
            path: operators::merge(&[path, edge], MergeMode::Intersect),
            transform: Affine::IDENTITY,
            rule: FillRule::NonZero,
            brush,
            opacity,
        });
        return;
    }
    let mut layer = LayerDraw::new(1.0, BlendMode::Normal, vec![item.clone()]);
    layer.clip = Some(Box::new(Cut::new(edge, FillRule::NonZero).draw.clone()));
    *item = DrawItem::Layer(layer);
}

/// `item` at each of `places`, as one where that can be.
fn repeated(item: &DrawItem, places: &[Vec2]) -> Vec<DrawItem> {
    let all = |path: &BezPath, transform: Affine| {
        let [a, b, c, d, ..] = transform.as_coeffs();
        let back = Affine::new([a, b, c, d, 0.0, 0.0]).inverse();
        let mut out = BezPath::with_capacity(path.elements().len() * places.len());
        for place in places {
            let by = Affine::translate((back * place.to_point()).to_vec2());
            out.extend(path.elements().iter().map(|e| by * *e));
        }
        out
    };
    match item {
        DrawItem::Fill(f)
            if matches!(f.brush, Brush::Solid(_)) && f.transform.determinant() != 0.0 =>
        {
            let path = all(&f.path, f.transform);
            vec![DrawItem::Fill(FillDraw { path, ..f.clone() })]
        }
        DrawItem::Stroke(s)
            if matches!(s.brush, Brush::Solid(_)) && s.transform.determinant() != 0.0 =>
        {
            let path = all(&s.path, s.transform);
            vec![DrawItem::Stroke(StrokeDraw { path, ..s.clone() })]
        }
        _ => {
            let at = |place: &Vec2| {
                let mut one = VectorScene {
                    items: vec![item.clone()],
                };
                one.transform(Affine::translate(*place));
                one.items
            };
            places.iter().flat_map(at).collect()
        }
    }
}

fn opaque([r, g, b]: [f64; 3]) -> [f32; 4] {
    [r as f32, g as f32, b as f32, 1.0]
}

fn solid(source: &Source) -> [f32; 4] {
    match source {
        Source::Color(space, values) => opaque(space.to_rgb(values)),
        Source::Pattern(..) => [0.5, 0.5, 0.5, 1.0],
    }
}

fn filled(path: BezPath, rule: FillRule, color: [f32; 4]) -> DrawItem {
    DrawItem::Fill(FillDraw {
        path,
        transform: Affine::IDENTITY,
        rule,
        brush: Brush::Solid(color),
        opacity: 1.0,
    })
}

fn filled_with(area: Rect, brush: Brush) -> DrawItem {
    DrawItem::Fill(FillDraw {
        path: area.to_path(0.1),
        transform: Affine::IDENTITY,
        rule: FillRule::NonZero,
        brush,
        opacity: 1.0,
    })
}

fn cap(v: i64) -> LineCap {
    match v {
        1 => LineCap::Round,
        2 => LineCap::Projecting,
        _ => LineCap::Butt,
    }
}

fn join(v: i64) -> LineJoin {
    match v {
        1 => LineJoin::Round,
        2 => LineJoin::Bevel,
        _ => LineJoin::Miter,
    }
}

fn set_dashes(style: &mut StrokeStyle, dashes: impl Iterator<Item = f64>, start: f64) {
    style.dashes = dashes.collect();
    if style.dashes.iter().sum::<f64>() <= 0.0 || style.dashes.iter().any(|d| *d < 0.0) {
        style.dashes.clear();
    }
    style.dash_offset = start;
}

fn rect(o: &Obj) -> Option<Rect> {
    let v: Vec<f64> = o.as_array()?.iter().filter_map(Obj::as_f64).collect();
    match *v.as_slice() {
        [a, b, c, d] => Some(Rect::new(a, b, c, d).abs()),
        _ => None,
    }
}

/// The picture between `BI` and `EI`, as if it were an object of its own.
fn inline_image(words: &mut Lexer<'_>) -> Obj {
    let mut dict = Dict::default();
    while let Some(word) = words.token() {
        let Token::Name(key) = word else { break };
        let key: &[u8] = match key.as_slice() {
            b"W" => b"Width",
            b"H" => b"Height",
            b"BPC" => b"BitsPerComponent",
            b"CS" => b"ColorSpace",
            b"F" => b"Filter",
            b"DP" => b"DecodeParms",
            b"D" => b"Decode",
            b"IM" => b"ImageMask",
            b"I" => b"Interpolate",
            other => other,
        };
        let Some(value) = words.object() else { break };
        dict.0.push((key.to_vec(), value));
    }
    // One white byte is after `ID`, and white is around `EI`.
    let (all, start) = (words.data, words.pos + 1);
    let white = |i: usize| all.get(i).is_none_or(|b| super::lexer::is_white(*b));
    let end = (start..all.len())
        .find(|i| all[*i..].starts_with(b"EI") && white(*i + 2) && *i > start && white(*i - 1));
    let end = end.unwrap_or(all.len());
    words.pos = (end + 2).min(all.len());
    let data = all.get(start..end).unwrap_or(&[]).to_vec();
    Obj::Stream(Rc::new(Stream { dict, data }))
}
