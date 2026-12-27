//! Illustrator's own data beside the PDF it copies (and inside a .ai file): the tree of
//! objects with their names, the artboards, and how the paths are painted. Where they say all
//! about the artwork ([`Native::document`]), the PDF, which takes Illustrator far longer, is
//! not needed; text, images and symbols are taken from it ([`arrange`]).
//!
//! The data are text in the operators of the published Illustrator format, compressed (zlib
//! until Illustrator 2023, zstd since): `u … U` a group, `q … Q` a clip group (its path ends in
//! `W`), `*u … *U` a compound path, `m L C V Y` a path that `f s b n` … end, `%AI5_BeginLayer`
//! a layer. An object's name follows it. Lowest object first. Effects are written as what they
//! draw. How paths are painted: [`look`].

mod appearance;
mod brushes;
pub(crate) mod drawing;
mod engine;
mod image;
mod look;
pub(crate) mod mesh;
mod moved;
pub(crate) mod palette;
mod parts;
pub(crate) mod pattern;
mod ramps;
pub(crate) mod save;
pub(crate) mod setup;
mod style;
mod text;
mod write;

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Arc;

use bae_model::{BezierPath, LineOrientation};
use bae_vector::kurbo::{Affine, Rect, Shape, Vec2};
use bae_vector::{BlendMode, Brush, Composite, FillRule, Paint, PaintKind};

use crate::doc::{
    AiDocument, AiEffect, AiGroup, AiImage, AiItem, AiLayer, AiMask, AiPath, AiText, Artboard,
};
use crate::unlike::{Difference, Unlike};
pub(crate) use look::place_gradient;
use look::{Look, Setup, numbers};
use pattern::{Pattern, Tiling};
use style::Styles;
use text::Texts;
pub use write::write_native;
pub(crate) use write::{Ids, number};

/// Coordinates here are y down, as everywhere in this crate.
#[derive(Debug, Default)]
pub(crate) struct Native {
    pub boards: Vec<Board>,
    /// The file's name, or what the document is called before it is saved.
    pub title: String,
    /// The layers, lowest first.
    layers: Vec<Node>,
    /// The first thing whose look the data do not say (or this module does not read).
    lacks: Option<String>,
    /// Whether it is kept at a tenth of its size.
    large: bool,
    /// Why a pattern is shown as a plain grey.
    pattern: Option<String>,
    /// What of the looks in the Appearance panel is there only as what it draws.
    drawn: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Board {
    pub name: String,
    pub rect: Rect,
    /// The same in every copy of the file, where it has one.
    pub id: String,
}

impl Board {
    pub(crate) fn unnamed(rect: Rect) -> Self {
        Board {
            name: String::new(),
            rect,
            id: String::new(),
        }
    }
}

#[derive(Clone, Debug)]
struct Node {
    kind: Kind,
    name: Option<String>,
    /// Of a path's points; of a clip group's path.
    bounds: Option<Rect>,
    /// A path with its look; a clip group's path while the group is open, where that is painted.
    path: Option<AiPath>,
    /// The path's stroke and fill, where these are patterns.
    tilings: [Option<Tiling>; 2],
    text: Option<AiText>,
    image: Option<AiImage>,
    /// Which of the data's images has its pixels.
    raw: Option<usize>,
    /// The symbol it is an instance of, and where that puts it; in a symbol, which may be there
    /// before the one it shows.
    symbol: Option<(String, Affine)>,
    /// A clip group's path.
    clip: Vec<BezierPath>,
    /// Of the even-odd rule.
    even_odd: bool,
    opacity: f64,
    blend: BlendMode,
    hidden: bool,
    isolated: bool,
    /// What of it is not here as it is in Illustrator.
    unlike: Vec<Difference>,
    /// Live effects, on all of it.
    effects: Vec<AiEffect>,
    /// The opacity mask on that, and its settings.
    mask: Option<(Box<Node>, MaskSettings)>,
    children: Vec<Node>,
    layer: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Kind {
    #[default]
    Group,
    Clip,
    Compound,
    Path,
    Text,
    /// An image, a symbol: whatever the PDF makes of it.
    Other,
}

/// The drawings of the symbols, each with what is lacking in it: that counts where it is used.
/// Documents have symbols that nothing in them shows.
#[derive(Default)]
struct Symbols(HashMap<String, (Node, Option<String>)>);

impl Symbols {
    /// Puts the drawing of its symbol into `instance`, those of the symbols in that, too: up to
    /// `deep` in one another. `Err`: what is lacking.
    fn show(&self, instance: &mut Node, deep: usize) -> Result<(), String> {
        let missing = || "a symbol".to_owned();
        let (name, place) = instance.symbol.take().ok_or_else(missing)?;
        let (drawing, lacks) = self.0.get(&name).filter(|_| deep > 0).ok_or_else(missing)?;
        if let Some(why) = lacks {
            return Err(why.clone());
        }
        instance.unlike.clone_from(&drawing.unlike);
        instance.children.clone_from(&drawing.children);
        for child in &mut instance.children {
            child.place(place);
            self.fill(child, deep - 1)?;
        }
        Ok(())
    }

    fn fill(&self, node: &mut Node, deep: usize) -> Result<(), String> {
        if node.symbol.is_some() {
            return self.show(node, deep);
        }
        let mask = node.mask.iter_mut().map(|(drawn, _)| &mut **drawn);
        let mut all = node.children.iter_mut().chain(mask);
        all.try_for_each(|n| self.fill(n, deep))
    }
}

/// While an object is read that has a look from the Appearance panel, after what it draws.
struct Own {
    name: Option<String>,
    /// What was lacking before the object, and what is in what it draws.
    before: Option<String>,
    drawn: Option<String>,
    look: Look,
}

/// While an opacity mask is read, in the dictionary of what has it.
struct Masking {
    set: MaskSettings,
    /// What was lacking before it.
    before: Option<String>,
    look: Look,
    unnamed: bool,
    unpainted: bool,
}

/// What the dictionary of an opacity mask says beside what is drawn.
#[derive(Clone, Copy, Debug, Default)]
struct MaskSettings {
    /// It is dark where nothing is drawn, else light.
    clipping: bool,
    inverted: bool,
    disabled: bool,
}

impl MaskSettings {
    /// Reads on in it, in whatever order the settings and the drawing are. `true`: up to the
    /// drawing, where `stop` asks for that; else past the end.
    fn read<'t>(&mut self, lines: &mut impl Iterator<Item = &'t str>, stop: bool) -> bool {
        while let Some(line) = lines.next().map(bare) {
            match line {
                "X=" if stop => return true,
                "X=" => {
                    lines.find(|l| bare(l) == "X+");
                }
                "1 /Bool (Clipping) ," => self.clipping = true,
                "1 /Bool (Inverted) ," => self.inverted = true,
                "1 /Bool (Disabled) ," => self.disabled = true,
                _ if line.starts_with("; (AI9_Mask)") => break,
                _ => {}
            }
        }
        false
    }
}

const MAX_SIZE: usize = 1 << 30;

/// Groups in groups deeper than this belong to the one at this depth: whoever nests deeper
/// than that gets one layer for it, and nothing that follows them runs out of stack.
const MAX_DEPTH: usize = 24;

/// The uncompressed text of `data`.
pub(crate) fn unpack(data: &[u8]) -> Option<Vec<u8>> {
    unpack_from(data)
}

pub(crate) fn unpack_from(mut from: impl std::io::Read) -> Option<Vec<u8>> {
    use std::io::Read;
    // (A small picture of it can be before what is packed.)
    let mut head = Vec::new();
    from.by_ref().take(1 << 20).read_to_end(&mut head).ok()?;
    let after = |mark: &[u8]| {
        let at = head.windows(mark.len()).position(|w| w == mark)?;
        Some(at + mark.len())
    };
    let mut out = Vec::new();
    if let Some(at) = after(b"%AI24_ZStandard_Data") {
        let begins = head[at..]
            .windows(4)
            .position(|w| w == b"\x28\xb5\x2f\xfd")?;
        let packed = head[at + begins..].chain(from);
        let mut reader = ruzstd::decoding::StreamingDecoder::new(packed).ok()?;
        (&mut reader)
            .take(MAX_SIZE as u64)
            .read_to_end(&mut out)
            .ok()?;
    } else if let Some(at) = after(b"%AI12_CompressedData") {
        let reader = flate2::read::ZlibDecoder::new(head[at..].chain(from));
        reader.take(MAX_SIZE as u64).read_to_end(&mut out).ok()?;
    } else {
        after(b"%!PS-Adobe")?;
        out = head;
        from.read_to_end(&mut out).ok()?;
    }
    // (It is there for as long as something is made of it.)
    out.shrink_to_fit();
    Some(out)
}

/// The path being drawn.
#[derive(Default)]
struct Pen(BezierPath);

impl Pen {
    /// A point: `x y m`, `x y L`, `x1 y1 x2 y2 x y C`, with one control on its end `V`, `Y`.
    fn point(&mut self, args: &str, op: u8) {
        let mut all = [0.0; 6];
        let mut n = 0;
        for v in numbers(args).take(6) {
            all[n] = v;
            n += 1;
        }
        let at = |i: usize| [all[i], -all[i + 1]];
        let path = &mut self.0;
        let from = path.vertices.last().copied();
        let (first, second, to) = match (op, n) {
            (b'C' | b'c', 6) => (Some(at(0)), at(2), at(4)),
            (b'V' | b'v', 4) => (None, at(0), at(2)),
            (b'Y' | b'y', 4) => (Some(at(0)), at(2), at(2)),
            (b'm' | b'L' | b'l', 2) => (None, at(0), at(0)),
            _ => return,
        };
        if let (Some(first), Some(from), Some(out)) = (first, from, path.out_tangents.last_mut()) {
            *out = [first[0] - from[0], first[1] - from[1]];
        }
        path.vertices.push(to);
        path.in_tangents
            .push([second[0] - to[0], second[1] - to[1]]);
        path.out_tangents.push([0.0; 2]);
    }

    /// Takes the path; closed, its last point is the first.
    fn end(&mut self, closed: bool) -> BezierPath {
        let mut path = std::mem::take(&mut self.0);
        path.closed = closed;
        let n = path.vertices.len();
        if closed && n > 1 && path.vertices[n - 1] == path.vertices[0] {
            path.vertices.pop();
            path.out_tangents.pop();
            path.in_tangents[0] = path.in_tangents.pop().unwrap_or_default();
        }
        // A closed point can be a dot: a line without a length, which has a place.
        if closed && path.vertices.len() == 1 {
            path.vertices.push(path.vertices[0]);
            path.in_tangents.push([0.0; 2]);
            path.out_tangents.push([0.0; 2]);
        }
        path
    }
}

impl Default for Node {
    fn default() -> Self {
        Node {
            kind: Kind::Group,
            name: None,
            bounds: None,
            path: None,
            tilings: [None, None],
            text: None,
            image: None,
            raw: None,
            symbol: None,
            clip: Vec::new(),
            even_odd: false,
            opacity: 1.0,
            blend: BlendMode::Normal,
            hidden: false,
            isolated: false,
            unlike: Vec::new(),
            effects: Vec::new(),
            mask: None,
            children: Vec::new(),
            layer: false,
        }
    }
}

impl Node {
    /// Where `by` puts it.
    fn place(&mut self, by: Affine) {
        let rect = |r: Rect| by.transform_rect_bbox(r);
        self.bounds = self.bounds.map(rect);
        let path = |p: &mut BezierPath| {
            let [a, b, c, d, x, y] = by.as_coeffs();
            for v in &mut p.vertices {
                *v = [a * v[0] + c * v[1] + x, b * v[0] + d * v[1] + y];
            }
            for t in p.in_tangents.iter_mut().chain(&mut p.out_tangents) {
                *t = [a * t[0] + c * t[1], b * t[0] + d * t[1]];
            }
        };
        self.clip.iter_mut().for_each(path);
        if let Some(p) = &mut self.path {
            p.subpaths.iter_mut().for_each(path);
            for paint in &mut p.paints {
                if let PaintKind::Stroke(s) = &mut paint.kind {
                    let larger = by.determinant().abs().sqrt();
                    s.width *= larger;
                    s.dash_offset *= larger;
                    s.dashes.iter_mut().for_each(|d| *d *= larger);
                }
                if let Brush::Gradient(g) = &mut paint.brush {
                    look::place_gradient(g, by);
                }
            }
        }
        if let Some(i) = &mut self.image {
            i.to_board = by * i.to_board;
        }
        if let Some(t) = &mut self.text {
            let turn = Affine::rotate(t.rotation.to_radians());
            let [w, h] = t.scale.map(|v| v / 100.0);
            let own = Affine::translate((t.position[0], t.position[1]))
                * turn
                * Affine::scale_non_uniform(w, h);
            let [a, b, c, d, x, y] = (by * own).as_coeffs();
            t.position = [x, y];
            t.rotation = b.atan2(a).to_degrees();
            t.scale = [a.hypot(b), c.hypot(d).copysign(a * d - b * c)].map(|v| v * 100.0);
        }
        for tiling in self.tilings.iter_mut().flatten() {
            tiling.to_page = by * tiling.to_page;
        }
        if let Some((_, place)) = &mut self.symbol {
            *place = by * *place;
        }
        if let Some((mask, _)) = &mut self.mask {
            mask.place(by);
        }
        self.children.iter_mut().for_each(|c| c.place(by));
    }
}

/// Reads the native data; `None` when it is another format.
pub(crate) fn read(data: &[u8]) -> Option<Native> {
    let data = unpack(data)?;
    let (text, pixels) = image::split(&data);
    // How many of its lines draw something, and how many of these are read below.
    let (drawn, mut seen) = (Cell::new(0), 0);
    let count = |line: &&str| drawn.set(drawn.get() + usize::from(draws(line)));
    let mut lines = text
        .split(['\r', '\n'])
        .map(str::trim_end)
        .inspect(count)
        .peekable();
    let mut out = Native::default();
    let title = text.lines().take(40).flat_map(|l| l.split('\r')).take(40);
    let title = title.filter_map(|l| l.strip_prefix("%%Title: (")?.trim_end().strip_suffix(')'));
    out.title = title.map(str::to_owned).next().unwrap_or_default();
    let mut raw = Vec::new();
    let mut boards = Boards::default();
    let mut setup = Setup::default();
    let mut look = Look::default();
    let mut texts = None;
    let mut symbols = Symbols::default();
    // The one being read, and what was lacking before it.
    let mut symbol: Option<(String, Option<String>)> = None;
    let mut patterns: HashMap<String, Arc<Pattern>> = HashMap::new();
    // Why not.
    let mut unread: HashMap<String, String> = HashMap::new();
    // The one being read, and what was lacking before it.
    let mut reading: Option<(String, Rect, Option<String>)> = None;
    let mut styles = Styles::default();
    // What was lacking before each of the open groups, and before the one that ended last.
    let mut lacked: Vec<Option<String>> = Vec::new();
    let mut before: Option<String> = None;
    let mut own: Option<Own> = None;
    let mut masking: Option<Masking> = None;
    // Every document has a few that nothing in it is filled with.
    let layers = text.find("%AI5_BeginLayer");
    let art = text
        .find("%AI14_BeginSymbol")
        .into_iter()
        .chain(layers)
        .min();
    let ruler = layers.and_then(|at| look::ruler(&text[..at]));
    let is_used = |name: &str| {
        let art = art.map_or("", |at| &text[at..]);
        art.contains(&format!("({name}) "))
    };
    // What is open, the outermost first; [0] holds the layers.
    let mut open = vec![Node::default()];
    let mut pen = Pen::default();
    let mut clipping = false;
    // Whether what comes next clips the group it is in: a text, or an open path (with `W`).
    let mut outlined = false;
    // How many groups are open beyond MAX_DEPTH.
    let mut deeper = 0;
    // The object that ended last: may have its name still to come, and, a group, its opacity.
    let (mut unnamed, mut unpainted) = (false, false);
    while let Some(mut line) = lines.next() {
        seen += usize::from(draws(line));
        if masking.is_some() {
            line = bare(line);
            if line == "X+" {
                let mut m = masking.take().expect("just seen");
                let drawn = open.pop().expect("opened for it");
                let whole = out.lacks.is_none();
                m.set.read(&mut lines, false);
                // (What is beside an inverted one that does not clip is not known.)
                let known = m.set.clipping || !m.set.inverted || drawn.is_one_image();
                // (A layer's own has nothing before it.)
                let last = open.last_mut().and_then(|n| n.children.last_mut());
                match last.filter(|_| known && whole) {
                    _ if m.set.disabled => {}
                    // (Seen through a text already: this one is on a group around that.)
                    Some(last) if last.mask.is_some() => {
                        let inside = std::mem::take(last);
                        (last.name, last.hidden) = (inside.name.clone(), inside.hidden);
                        last.children.push(inside);
                        last.mask = Some((Box::new(drawn), m.set));
                    }
                    Some(last) => last.mask = Some((Box::new(drawn), m.set)),
                    None => last_one(&mut open).unlike.push(Difference::OpacityMask),
                }
                (out.lacks, look) = (m.before, m.look);
                (unnamed, unpainted) = (m.unnamed, m.unpainted);
                continue;
            }
            if line == "/ArtDictionary :" {
                dictionary(&mut lines, &mut out);
                continue;
            }
        } else if own.is_some() {
            match line.strip_prefix("%_") {
                Some(rest) => {
                    line = rest;
                    if line == "/ArtDictionary :" {
                        let name = dictionary(&mut lines, &mut out);
                        if let Some(last) = open.last_mut().and_then(|n| n.children.last_mut()) {
                            last.name = name.clone().or(last.name.take());
                        }
                        if let Some(own) = &mut own {
                            own.name = name.or(own.name.take());
                        }
                        continue;
                    }
                }
                None => {
                    let Own {
                        name,
                        before,
                        drawn,
                        look: next,
                    } = own.take().expect("just seen");
                    look = next;
                    let read = open.pop().expect("opened for it");
                    let style = line
                        .strip_suffix(" XW")
                        .and_then(|l| quoted(l.split_once(' ')?.1));
                    let parent = open.last_mut().expect("the layer at least");
                    let object = <[Node; 1]>::try_from(read.children).ok();
                    let shown = parent.children.last_mut();
                    if let Some(shown) = shown.filter(|_| object.is_none()) {
                        shown.name = name.or(shown.name.take());
                    }
                    let shown = parent.children.last();
                    if let Some(((style, [object]), shown)) = style.zip(object).zip(shown) {
                        let name = object.name.clone().or_else(|| shown.name.clone());
                        let hidden = shown.hidden;
                        let made = match &out.lacks {
                            // (What places a symbol does not change its effects.)
                            _ if symbol.is_some() => Err("an effect in a symbol".into()),
                            None => styles.apply(&style, object, shown, &setup),
                            Some(what) => Err(what.clone()),
                        };
                        let shown = parent.children.last_mut().expect("just seen");
                        match made {
                            Ok(mut node) => {
                                (node.name, node.hidden) = (name, hidden);
                                *shown = node;
                                out.lacks = before;
                                (unnamed, unpainted) = (false, false);
                                continue;
                            }
                            Err(why) => {
                                shown.name = name;
                                let told = symbol.is_none() && styles.has(&style);
                                out.drawn.extend(told.then_some(why));
                            }
                        }
                    }
                    out.lacks = drawn;
                }
            }
        }
        if reading.is_some() {
            // Its drawing is in comments; so are the dictionaries of what is in it.
            line = line.strip_prefix("%_").unwrap_or(line);
            if line == "E" {
                continue;
            }
            if line.starts_with('/') && line.ends_with(" :") && line != "/AI11Text :" {
                let mut depth = 1;
                while depth > 0
                    && let Some(line) = lines.next()
                {
                    depth += dictionaries(line);
                }
                continue;
            }
        }
        if let Some(rest) = line.strip_prefix('%') {
            match rest {
                "AI5_BeginLayer" => {
                    if open.len() == 1 && open[0].children.is_empty() {
                        setup.read_profile(&text);
                    }
                    open.push(Node {
                        layer: true,
                        ..Node::default()
                    });
                }
                // What a symbol looks like, in the same operators.
                "AI14_BeginSymbol" if open.len() == 1 => {
                    setup.read_profile(&text);
                    look = Look::on_canvas(ruler);
                    let name = lines.next().and_then(quoted).unwrap_or_default();
                    symbol = Some((name, out.lacks.take()));
                    open.push(Node::default());
                }
                "AI10_EndSymbol" => {
                    look = Look::default();
                    while open.len() > 1 {
                        close(&mut open);
                    }
                    let drawing = open[0].children.pop();
                    if let Some((name, lacks)) = symbol.take() {
                        let why = std::mem::replace(&mut out.lacks, lacks);
                        symbols.0.extend(drawing.map(|d| (name, (d, why))));
                    }
                }
                // (`E`, the end of its drawing, comes before it.)
                "AI3_EndPattern" => {
                    look = Look::default();
                    while open.len() > 1 {
                        close(&mut open);
                    }
                    if let (Some((name, area, before)), Some(mut drawing)) =
                        (reading.take(), open[0].children.pop())
                    {
                        // (It is drawn before the others are there.)
                        drawing.images(&mut |at: usize, image: &mut AiImage| {
                            image.pixels = Some(Arc::new(image::decoded(&raw[at], &setup)));
                        });
                        match std::mem::replace(&mut out.lacks, before) {
                            None => {
                                let read = Pattern {
                                    name: name.clone(),
                                    area,
                                    drawing,
                                };
                                patterns.insert(name, Arc::new(read));
                            }
                            Some(why) => _ = unread.insert(name, why),
                        }
                    }
                }
                _ if open.len() == 1 && rest.starts_with("AI3_BeginPattern: ") => {
                    let name = rest.split_once(' ').and_then(|(_, name)| quoted(name));
                    let area = (lines.next())
                        .and_then(|l| look::list(l.rsplit_once(") ")?.1))
                        .map(|[x0, y0, x1, y1]| Rect::new(x0, -y1, x1, -y0))
                        .filter(|a| a.width() > 0.0 && a.height() > 0.0);
                    match name.zip(area).filter(|(name, _)| is_used(name)) {
                        Some((name, area)) => {
                            setup.read_profile(&text);
                            look = Look::on_canvas(ruler);
                            reading = Some((name, area, out.lacks.take()));
                            open.push(Node::default());
                        }
                        None => _ = lines.find(|l| *l == "%AI3_EndPattern"),
                    }
                }
                "AI5_EndLayer--" => {
                    deeper = 0;
                    lacked.clear();
                    unnamed = close(&mut open);
                    unpainted = false;
                }
                _ if rest.starts_with("AI5_BeginRaster") || rest == "AI5_BeginPlace" => {
                    let (kind, number) = rest[9..].split_once(' ').unwrap_or((&rest[9..], ""));
                    let end = format!("%AI5_End{kind}");
                    let header = lines.by_ref().map(bare).take_while(|l| *l != end);
                    let image = match kind {
                        "Raster" => {
                            let pixels = number.parse().ok().and_then(|n: usize| pixels.get(n));
                            let pixels = pixels.copied().unwrap_or_default();
                            let image = image::embedded(header, pixels, &setup);
                            image.map(|(image, of_it)| {
                                raw.push(of_it);
                                (image, Some(raw.len() - 1))
                            })
                        }
                        _ => image::linked(header).map(|image| (image, None)),
                    };
                    // (Of a brush, before the first layer.)
                    if open.len() == 1 {
                        continue;
                    }
                    add(&mut open, Kind::Other);
                    (unnamed, unpainted) = (true, false);
                    let Some((mut image, pixels)) = image else {
                        out.lack("an image of another kind");
                        continue;
                    };
                    // What a linked file looks like comes after it, as a group's does.
                    unpainted = image.file.is_some();
                    if !unpainted {
                        (image.opacity, image.blend) = (look.opacity, look.blend);
                    }
                    image.hidden = look.hidden;
                    image.to_board = look.canvas_to_paths() * image.to_board;
                    let new = open.last_mut().and_then(|n| n.children.last_mut());
                    let new = new.expect("just added");
                    (new.image, new.raw) = (Some(image), pixels);
                }
                _ if open.len() == 1 => {
                    setup.comment(rest);
                    out.large = setup.large;
                    boards.line(rest, &mut out.boards);
                }
                "_/Mask :" => {
                    let mut set = MaskSettings::default();
                    let known = deeper == 0 && reading.is_none();
                    if set.read(&mut lines, known) {
                        masking = Some(Masking {
                            set,
                            before: out.lacks.take(),
                            look: look.clone(),
                            unnamed,
                            unpainted,
                        });
                        open.push(Node::default());
                    } else if !set.disabled {
                        last_one(&mut open).unlike.push(Difference::OpacityMask);
                    }
                }
                _ if rest.ends_with(" /Real (AI11TextWrapOffset) ,") => {
                    if let Some(last) = open.last_mut().and_then(|n| n.children.last_mut()) {
                        last.unlike.push(Difference::TextWrap);
                    }
                }
                // The name of the object just ended; a layer's own is in its `Ln`.
                _ => {
                    if unnamed
                        && let Some(id) = rest.strip_prefix("_/XMLUID : (")
                        && let Some((id, _)) = id.split_once(") ; (AI10_ArtUID)")
                        && let Some(last) = open.last_mut().and_then(|n| n.children.last_mut())
                    {
                        last.name = plain_name(id);
                    }
                }
            }
            continue;
        }
        let (args, op) = line.rsplit_once(' ').unwrap_or(("", line));
        if open.len() == 1 {
            if line == "/KnownStyle :" {
                // (There can be drawings in it, as what a solid shows on its sides.)
                let mut lines = lines.by_ref().inspect(|l| seen += usize::from(draws(l)));
                styles.read(&mut lines, &setup);
                continue;
            }
            setup.line(args, op);
            continue;
        }
        match line {
            "u" | "*u" | "q" if open.len() > MAX_DEPTH => {
                deeper += 1;
                continue;
            }
            "U" | "*U" | "Q" if deeper > 0 => {
                deeper -= 1;
                (unnamed, unpainted) = (false, false);
                continue;
            }
            "u" | "*u" | "q" => {
                lacked.push(out.lacks.clone());
                open.push(Node {
                    kind: match line {
                        "u" => Kind::Group,
                        "q" => Kind::Clip,
                        _ => Kind::Compound,
                    },
                    hidden: look.hidden,
                    ..Node::default()
                });
                (unnamed, unpainted) = (false, false);
                continue;
            }
            "U" | "*U" | "Q" => {
                before = lacked.pop().flatten();
                // (A compound shape can be of texts, too.)
                if line == "*U"
                    && open
                        .last()
                        .is_some_and(|n| n.children.iter().any(is_not_path))
                {
                    out.lack("a compound path of other things");
                }
                unnamed = close(&mut open);
                unpainted = unnamed && line != "*U";
                continue;
            }
            "/AI11Text :" => {
                add(&mut open, Kind::Text);
                let block = lines.by_ref().map(|l| {
                    seen += usize::from(draws(l));
                    bare(l)
                });
                let block: Vec<&str> = block.take_while(|l| *l != ";").collect();
                let hidden = look.hidden;
                // Its frame is drawn in there, in the same operators; what they say of colours
                // is so for what comes after the text, too.
                let mut framed = false;
                for line in &block {
                    let (args, op) = line.rsplit_once(' ').unwrap_or(("", line));
                    framed |= matches!(*line, "f" | "F" | "s" | "S" | "b" | "B");
                    if !line.starts_with(['%', '/']) && !op.starts_with(',') {
                        look.line(args, op, &setup);
                    }
                }
                let texts = texts.get_or_insert_with(|| Texts::read(&text, &setup));
                match texts.of(block.into_iter()) {
                    Ok((mut text, unlike)) => {
                        text.hidden = hidden;
                        let new = open.last_mut().and_then(|n| n.children.last_mut());
                        let new = new.expect("just added");
                        (new.text, new.unlike) = (Some(text), unlike);
                        if symbol.is_some() {
                            new.place(look.canvas_to_paths());
                        }
                        if framed {
                            new.unlike.push(Difference::TextFrame);
                        }
                    }
                    Err(what) => out.lack(what),
                }
                (unnamed, unpainted) = (true, true);
                if std::mem::take(&mut outlined) {
                    if !clipped_by_text(open.last_mut().expect("the layer at least")) {
                        out.lack("a clipping text with a look");
                    }
                    (unnamed, unpainted) = (false, false);
                }
                continue;
            }
            "/Mesh X!" => {
                let mesh = lines.by_ref().map(bare).take_while(|l| *l != "/End X!");
                let mesh = mesh::image(mesh, &setup);
                add(&mut open, Kind::Other);
                let Some(mut image) = mesh else {
                    out.lack("a gradient mesh");
                    continue;
                };
                image.hidden = look.hidden;
                image.to_board = look.canvas_to_paths() * image.to_board;
                let new = open.last_mut().and_then(|n| n.children.last_mut());
                new.expect("just added").image = Some(image);
                (unnamed, unpainted) = (true, true);
                continue;
            }
            "/SymbolInstance :" => {
                let mut name = None;
                let mut place = None;
                for line in lines.by_ref().map(bare).take_while(|l| *l != ";") {
                    if let Some(shown) = line.strip_suffix(" /SymbolRef ,") {
                        name = quoted(shown);
                    } else if let Some(m) = line.strip_suffix(" /RTransformMatrix") {
                        place = look::list(m).map(image::to_page);
                    }
                }
                add(&mut open, Kind::Group);
                let new = open.last_mut().and_then(|n| n.children.last_mut());
                let new = new.expect("just added");
                new.hidden = look.hidden;
                new.symbol = name
                    .zip(place)
                    .map(|(name, place)| (name, look.canvas_to_paths() * place));
                // (In a symbol: where that is used.)
                if symbol.is_none() {
                    let lacks = symbols.show(new, MAX_DEPTH);
                    if let Err(why) = lacks {
                        out.lack(&why);
                    }
                }
                (unnamed, unpainted) = (true, true);
                continue;
            }
            "W" | "W*" => {
                (clipping, outlined) = (true, false);
                continue;
            }
            "H" => {
                outlined = true;
                continue;
            }
            _ => {}
        }
        match op {
            "m" | "L" | "l" | "C" | "c" | "V" | "v" | "Y" | "y" => {
                pen.point(args, op.as_bytes()[0]);
            }
            "f" | "F" | "s" | "S" | "b" | "B" | "n" | "N" => {
                let path = pen.end(op.as_bytes()[0].is_ascii_lowercase());
                let clips = std::mem::take(&mut clipping);
                // (An image ends with `N`.)
                if path.vertices.is_empty() {
                    continue;
                }
                (unnamed, unpainted) = (false, false);
                let bounds = bounds(&path.vertices);
                // (Its look says how it is painted.)
                let plain = own.is_some() && bounds.is_some() && !clips && op == "n";
                let shown = plain || bounds.is_some() && !matches!(op, "n" | "N");
                if clips {
                    let plain = look.patterns(op).iter().all(Option::is_none);
                    let painted = look.paint(vec![path.clone()], op, &setup);
                    let painted = painted.filter(|_| shown && plain);
                    if shown && painted.is_none() {
                        out.lack("a painted clipping path");
                    }
                    if deeper > 0 {
                        continue;
                    }
                    // A compound clipping path is in the clip group's compound.
                    let mut above = open.iter_mut().rev();
                    if let Some(clip) = above.find(|n| n.kind == Kind::Clip) {
                        clip.bounds = union(clip.bounds, bounds);
                        clip.clip.push(path);
                        clip.even_odd |= look.even_odd;
                        if let Some(mut painted) = painted {
                            let before = clip.path.take().map_or(Vec::new(), |p| p.subpaths);
                            painted.subpaths.splice(0..0, before);
                            clip.path = Some(painted);
                        }
                    }
                    continue;
                }
                if !shown {
                    continue;
                }
                let drawn = match plain {
                    true => Some(AiPath::new(vec![path])),
                    false => look.paint(vec![path], op, &setup),
                };
                if drawn.is_none() {
                    out.lack("a gradient or a colour of another kind");
                }
                let mut grey = false;
                let tilings = look.patterns(op).map(|named| {
                    let named = named?;
                    let known = named.and_then(|named| {
                        let pattern = patterns.get(&named.name)?;
                        let to_page = look.canvas_to_paths() * named.to_page;
                        Some(Tiling {
                            pattern: pattern.clone(),
                            to_page,
                        })
                    });
                    if known.is_none() {
                        grey = true;
                        let why = named.and_then(|n| unread.get(&n.name)).cloned();
                        out.pattern =
                            Some(why.unwrap_or_else(|| "its drawing is not there".into()));
                    }
                    known
                });
                // (Also in groups in it: letters made outlines are in one each.)
                let Some(top) = open.iter_mut().find(|n| n.kind == Kind::Compound) else {
                    add(&mut open, Kind::Path);
                    let new = open.last_mut().and_then(|n| n.children.last_mut());
                    let new = new.expect("just added");
                    (new.bounds, new.path, new.tilings) = (bounds, drawn, tilings);
                    new.unlike.extend(grey.then_some(Difference::Pattern));
                    unnamed = true;
                    continue;
                };
                // All its paths look like the last one.
                let before = top.path.take().map_or(Vec::new(), |p| p.subpaths);
                top.bounds = union(top.bounds, bounds);
                top.tilings = tilings;
                top.unlike.clear();
                top.unlike.extend(grey.then_some(Difference::Pattern));
                top.path = drawn.map(|mut drawn| {
                    drawn.subpaths.splice(0..0, before);
                    drawn
                });
            }
            // A guide; nothing is drawn.
            "*" => {
                pen.end(false);
                unnamed = false;
            }
            // Its first number: whether the layer is shown.
            "Lb" => {
                if let Some(layer) = open.last_mut() {
                    layer.hidden = args.starts_with("0 ");
                }
            }
            // What the layer looks like as a whole comes last in it.
            "XW" if args.starts_with('7') => {
                if let Some(layer) = open.last_mut() {
                    (layer.opacity, layer.blend) = (look.opacity, look.blend);
                }
            }
            "Ln" => {
                if let (Some(layer), Some(name)) = (open.last_mut(), quoted(args)) {
                    layer.name = Some(name);
                }
            }
            _ => {
                if !look.line(args, op, &setup) {
                    out.lack(op);
                }
                // After a group comes what it looks like: `Xy` where that is new, then `XW`
                // with 9 for a group like any other. A text's look comes after it, too.
                let given = match op {
                    "Xy" => true,
                    "XW" => !args.starts_with('9'),
                    _ => false,
                };
                if op == "XW" || given {
                    let last = open.last_mut().and_then(|n| n.children.last_mut());
                    if let Some(last) = last.filter(|_| unpainted && given) {
                        (last.opacity, last.blend) = (look.opacity, look.blend);
                        last.isolated = look.isolated;
                        if look.knockout && last.kind != Kind::Text {
                            last.unlike.retain(|u| *u != Difference::Knockout);
                            last.unlike.push(Difference::Knockout);
                        }
                    }
                    unpainted = false;
                }
                // What it draws has ended; the object itself follows, in comments, which say
                // nothing about those after it.
                let looks = ["6 () XW", "9 () XW"].contains(&line)
                    && lines.peek().is_some_and(|next| {
                        next.starts_with("%_") && !next.starts_with("%_/ArtDictionary")
                    });
                let plain = own.is_none() && masking.is_none() && reading.is_none();
                if looks && plain && deeper == 0 {
                    own = Some(Own {
                        name: None,
                        before: before.take(),
                        drawn: out.lacks.take(),
                        look: look.clone(),
                    });
                    open.push(Node::default());
                }
            }
        }
    }
    // Something above took more for its own than it should have.
    if drawn.get() != seen || reading.is_some() || symbol.is_some() {
        out.lack("a part that was passed over");
    }
    while open.len() > 1 {
        close(&mut open);
    }
    out.layers = open.pop()?.children;
    // Pictures of effects that are there otherwise have gone by now.
    // (Those that all instances of a symbol have are the same.)
    let mut decoded = vec![None; raw.len()];
    let mut pixels = |at: usize, image: &mut AiImage| {
        let new = || Arc::new(image::decoded(&raw[at], &setup));
        image.pixels = Some(decoded[at].get_or_insert_with(new).clone());
    };
    out.layers.iter_mut().for_each(|n| n.images(&mut pixels));
    // The PDF has what a mask makes of the picture, but no images.
    if out.masked() && !out.any(&|n| n.image.is_some()) {
        out.lack("an opacity mask");
    }
    (!out.layers.is_empty()).then_some(out)
}

/// What comments are about: the object just ended, or the layer.
fn last_one(open: &mut [Node]) -> &mut Node {
    let top = open.last_mut().expect("the layer at least");
    match top.children.is_empty() {
        true => top,
        false => top.children.last_mut().expect("there is one"),
    }
}

fn add(open: &mut [Node], kind: Kind) {
    if let Some(top) = open.last_mut() {
        top.children.push(Node {
            kind,
            ..Node::default()
        });
    }
}

/// Ends the innermost open object; whether it is one that is drawn. Something ended more often
/// than begun is ignored.
fn close(open: &mut Vec<Node>) -> bool {
    if open.len() < 2 {
        return false;
    }
    let mut node = open.pop().expect("two are open");
    if node.kind == Kind::Compound {
        node.kind = Kind::Path;
        // (What is left of the groups in it.)
        node.children.clear();
        // (Of a clipping path nothing is left.)
        if node.bounds.is_none() {
            return false;
        }
    }
    // A clipping path with a fill and a stroke: that is below all it cuts, this above, uncut.
    if let Some(path) = node.path.take_if(|_| node.kind == Kind::Clip) {
        let part = |fill: bool| {
            let mut path = path.clone();
            path.paints
                .retain(|p| matches!(p.kind, PaintKind::Fill(_)) == fill);
            Some(Node {
                kind: Kind::Path,
                bounds: node.bounds,
                path: (!path.paints.is_empty()).then_some(path),
                ..Node::default()
            })
            .filter(|n| n.path.is_some())
        };
        let (below, above) = (part(true), part(false));
        node = Node {
            children: below.into_iter().chain([node]).chain(above).collect(),
            ..Node::default()
        };
    }
    open.last_mut().expect("one is open").children.push(node);
    true
}

/// Makes the text at the end of the clip group `group` its mask: what is in the group is seen
/// through the letters. `false`: here it cannot be, for it is drawn as well, or beside a path.
fn clipped_by_text(group: &mut Node) -> bool {
    if group.kind != Kind::Clip && group.mask.is_none() || !group.clip.is_empty() {
        return false;
    }
    let Some(mut text) = group.children.pop() else {
        return false;
    };
    let Some(document) = text.text.as_mut().and_then(|t| t.document.as_mut()) else {
        return false;
    };
    let runs = document.runs.iter_mut().map(|r| &mut r.style);
    for style in runs.chain([&mut document.style]) {
        if style.fill_color[3] > 0.0 || style.stroke_color.is_some() {
            return false;
        }
        style.fill_color = [1.0; 4];
    }
    group.unlike.append(&mut text.unlike);
    group.kind = Kind::Group;
    let set = MaskSettings {
        clipping: true,
        ..MaskSettings::default()
    };
    let (mask, _) = group
        .mask
        .get_or_insert_with(|| (Box::new(Node::default()), set));
    mask.children.push(text);
    true
}

/// Whether an object is drawn with this line.
fn draws(line: &str) -> bool {
    let object = [
        "/AI11Text :",
        "/SymbolInstance :",
        "%AI5_BeginRaster",
        "%AI5_BeginPlace",
    ];
    match line.len() {
        0 => false,
        1 => matches!(line, "f" | "F" | "s" | "S" | "b" | "B" | "n" | "N"),
        _ => line.len() > 10 && object.contains(&line),
    }
}

/// How many dictionaries begin in this line of one, less those that end. Those in it end with
/// their names: `; (ai::LiveShape) ,`.
fn dictionaries(line: &str) -> i32 {
    let line = line.strip_prefix("%_").unwrap_or(line);
    // (`/Dictionary : /NotRecorded ,` begins one, `/XMLUID : (a) ; (AI10_ArtUID) ,` is whole.)
    let begins = line.ends_with(" :") || line.contains(" : ") && !line.contains(" ; ");
    i32::from(line.starts_with('/') && begins) - i32::from(line.starts_with(';'))
}

/// Whether there is something else than groups in `node`.
fn is_not_path(node: &Node) -> bool {
    node.kind != Kind::Group || node.children.iter().any(is_not_path)
}

fn bounds(points: &[[f64; 2]]) -> Option<Rect> {
    let first = points.first()?;
    let start = Rect::new(first[0], first[1], first[0], first[1]);
    Some(points.iter().fold(start, |r, p| {
        Rect::new(
            r.x0.min(p[0]),
            r.y0.min(p[1]),
            r.x1.max(p[0]),
            r.y1.max(p[1]),
        )
    }))
}

fn union(a: Option<Rect>, b: Option<Rect>) -> Option<Rect> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.union(b)),
        (a, b) => a.or(b),
    }
}

impl Node {
    /// Calls `with` for each embedded image in it, with where its pixels are.
    fn images(&mut self, with: &mut impl FnMut(usize, &mut AiImage)) {
        if let (Some(image), Some(at)) = (&mut self.image, self.raw) {
            with(at, image);
        }
        let mask = self.mask.iter_mut().map(|(drawn, _)| &mut **drawn);
        for node in self.children.iter_mut().chain(mask) {
            node.images(with);
        }
    }

    /// Whether an image is all there is in it, as in the masks that effects make: these cover
    /// what they are on.
    fn is_one_image(&self) -> bool {
        match self.children.as_slice() {
            [] => self.image.is_some(),
            [one] => one.is_one_image(),
            _ => false,
        }
    }

    /// Whether what is below it shows through somewhere.
    fn see_through(&self) -> bool {
        let through = |opacity, blend| opacity < 1.0 || blend != BlendMode::Normal;
        let clear = |c: &[f32; 4]| c[3] < 1.0;
        let of_path = |p: &AiPath| {
            through(p.opacity, p.blend)
                || p.paints.iter().any(|p| match &p.brush {
                    Brush::Solid(c) => clear(c),
                    Brush::Gradient(g) => g.stops.iter().any(|s| clear(&s.color)),
                })
        };
        through(self.opacity, self.blend)
            || self.image.is_some()
            || self.path.as_ref().is_some_and(of_path)
            || (self.text.as_ref()).is_some_and(|t| through(t.opacity, t.blend))
            || self.children.iter().any(Node::see_through)
    }
}

impl Native {
    /// Whether something in it is as `what` says.
    fn any(&self, what: &impl Fn(&Node) -> bool) -> bool {
        fn within(node: &Node, what: &impl Fn(&Node) -> bool) -> bool {
            what(node) || node.children.iter().any(|n| within(n, what))
        }
        self.layers.iter().any(|n| within(n, what))
    }

    fn masked(&self) -> bool {
        self.any(&|n| n.unlike.contains(&Difference::OpacityMask))
    }

    fn lack(&mut self, what: &str) {
        self.lacks.get_or_insert_with(|| what.to_owned());
    }

    /// Why there is no [`Native::document`].
    pub fn lacks(&self) -> Option<&str> {
        self.lacks.as_deref()
    }

    /// What of the objects is not here as it is in Illustrator.
    pub fn unlike(&self) -> Vec<Unlike> {
        fn all(node: &Node, within: Option<&str>, out: &mut Vec<Unlike>) {
            if node.hidden {
                return;
            }
            let text = || {
                let text = node.text.as_ref()?.text.trim();
                let line = text.split(['\r', '\n']).next()?;
                Some(line.chars().take(24).collect::<String>())
            };
            let own = node.name.clone().or_else(text).filter(|n| !n.is_empty());
            let name = own.as_deref().or(within);
            // (What is opaque hides what is below it in any group.)
            let through = || node.children.iter().skip(1).any(Node::see_through);
            let differs = |u: &&Difference| **u != Difference::Knockout || through();
            let new = node.unlike.iter().filter(differs);
            out.extend(new.map(|u| Unlike::new(*u, name.map(str::to_owned))));
            node.children.iter().rev().for_each(|c| all(c, name, out));
        }
        let mut out = Vec::new();
        if self.large {
            out.push(Unlike::new(Difference::LargeCanvas, None));
        }
        for layer in self.layers.iter().rev() {
            all(layer, None, &mut out);
        }
        // Only a text in a box runs around things.
        let boxed = |n: &Node| {
            let document = n.text.as_ref().and_then(|t| t.document.as_ref());
            document.is_some_and(|d| d.box_size.is_some())
        };
        if !self.any(&boxed) {
            out.retain(|u| u.what != Difference::TextWrap);
        }
        out
    }

    /// The artwork and the artboards on its page, a rectangle around it. `None` where the
    /// data do not say how all of it looks.
    pub fn document(&self) -> Option<(AiDocument, Vec<Board>)> {
        if self.lacks.is_some() {
            return None;
        }
        let mut layers = Vec::new();
        for node in self.layers.iter().rev().filter(|n| !n.hidden) {
            let mut layer = AiLayer::new(node.name.clone().unwrap_or_else(|| "Layer".into()));
            layer.items = seen_through(node, items(node));
            if !layer.items.is_empty() {
                layers.push(layer);
            }
        }
        let all = layers
            .iter()
            .flat_map(|l| &l.items)
            .map(|i| extent(i, false));
        let page = all.fold(None, union)?;
        let by = Vec2::new(-page.x0, -page.y0);
        let items = layers.iter_mut().flat_map(|l| &mut l.items);
        items.for_each(|i| shifted(i, by));
        let mut board = Artboard::new("", [page.width(), page.height()]);
        board.layers = layers;
        let mut doc = AiDocument {
            artboards: vec![board],
            ..AiDocument::default()
        };
        doc.unlike = self.unlike();
        if let Some(why) = &self.pattern {
            let text = format!("a pattern is shown grey: {why}");
            doc.warnings.push(text);
        }
        if self.masked() {
            let text = "an opacity mask is left out: with images the PDF does not do";
            doc.warnings.push(text.into());
        }
        let mut drawn = self.drawn.clone();
        drawn.sort_unstable();
        drawn.dedup();
        let drawn = drawn
            .iter()
            .map(|why| format!("shown as Illustrator draws it: {why}"));
        doc.warnings.extend(drawn);
        let boards = self.boards.iter().map(|b| Board {
            name: b.name.clone(),
            rect: b.rect + by,
            id: b.id.clone(),
        });
        Some((doc, boards.collect()))
    }
}

/// `items`, all that is in the layer `node`, with the opacity and the blending mode that has as
/// a whole. Objects beside each other have it each, and stay layers of their own; others are a
/// group that has it.
fn seen_through(node: &Node, mut items: Vec<AiItem>) -> Vec<AiItem> {
    /// With more objects than this they are one layer anyway.
    const MANY: usize = 100;
    if node.opacity == 1.0 && node.blend == BlendMode::Normal {
        return items;
    }
    let blend = |item: &AiItem| match item {
        AiItem::Group(g) => g.blend,
        AiItem::Path(p) => p.blend,
        AiItem::Text(t) => t.blend,
        AiItem::Image(i) => i.blend,
    };
    let apart = || {
        let areas: Vec<Rect> = items.iter().filter_map(|i| extent(i, true)).collect();
        let over = |a: &Rect, b: &Rect| a.intersect(*b).area() > 0.0;
        let mut rest = areas.as_slice();
        while let Some((first, others)) = rest.split_first() {
            if others.iter().any(|other| over(first, other)) {
                return false;
            }
            rest = others;
        }
        true
    };
    let one_mode = |i: &AiItem| node.blend == BlendMode::Normal || blend(i) == BlendMode::Normal;
    if items.len() > MANY || !items.iter().all(one_mode) || !apart() {
        let mut group = AiGroup::new(node.name.clone());
        (group.opacity, group.blend) = (node.opacity, node.blend);
        group.items = items;
        return vec![AiItem::Group(group)];
    }
    for item in &mut items {
        let (opacity, blend) = match item {
            AiItem::Group(g) => (&mut g.opacity, &mut g.blend),
            AiItem::Path(p) => (&mut p.opacity, &mut p.blend),
            AiItem::Text(t) => (&mut t.opacity, &mut t.blend),
            AiItem::Image(i) => (&mut i.opacity, &mut i.blend),
        };
        *opacity *= node.opacity;
        if *blend == BlendMode::Normal {
            *blend = node.blend;
        }
    }
    items
}

/// What is in `node`, topmost first.
fn items(node: &Node) -> Vec<AiItem> {
    let plain = |n: &Node, below: Option<&Node>| match n.kind {
        Kind::Group | Kind::Clip => {
            let mut group = AiGroup::new(n.name.clone());
            group.opacity = n.opacity;
            group.blend = n.blend;
            group.isolated = n.isolated;
            group.hidden = n.hidden;
            group.clip = (n.kind == Kind::Clip).then(|| n.clip.clone());
            if let Some(clip) = group.clip.as_mut().filter(|_| n.even_odd) {
                crate::clip::nonzero(clip);
            }
            group.items = items(n);
            (!group.items.is_empty()).then_some(AiItem::Group(group))
        }
        Kind::Text => {
            let mut text = n.text.clone()?;
            text.name.clone_from(&n.name);
            (text.opacity, text.blend) = (n.opacity, n.blend);
            Some(AiItem::Text(text))
        }
        Kind::Other => {
            let mut image = n.image.clone()?;
            image.name = n.name.clone().or(image.name);
            // (An embedded one has them already.)
            if n.raw.is_none() {
                (image.opacity, image.blend) = (n.opacity, n.blend);
            }
            Some(AiItem::Image(image))
        }
        _ => {
            let mut path = n.path.clone()?;
            path.name.clone_from(&n.name);
            Some(match &n.tilings {
                [None, None] => AiItem::Path(path),
                _ => {
                    let ground = below.and_then(|b| ground(b, &path));
                    pattern::filled(path, &n.tilings, ground)
                }
            })
        }
    };
    // With effects or a mask: a group of it alone that has them.
    let item = |(i, n): (usize, &Node)| {
        // (What lies in a layer is an object of its own.)
        let below = i.checked_sub(1).filter(|_| !node.layer);
        let below = below.map(|i| &node.children[i]);
        if n.effects.is_empty() && n.mask.is_none() {
            return plain(n, below).map(unwrapped);
        }
        let inside = plain(
            &Node {
                opacity: 1.0,
                blend: BlendMode::Normal,
                effects: Vec::new(),
                mask: None,
                ..n.clone()
            },
            below,
        )?;
        let mut group = AiGroup::new(n.name.clone());
        (group.opacity, group.blend) = (n.opacity, n.blend);
        group.hidden = n.hidden;
        group.effects.clone_from(&n.effects);
        group.items.push(inside);
        if let Some((drawn, set)) = &n.mask {
            let mut mask = AiMask {
                inverted: set.inverted,
                items: items(drawn),
            };
            if !set.clipping && !drawn.is_one_image() {
                let all = extent(&AiItem::Group(group.clone()), true);
                mask.items
                    .extend(all.map(|area| AiItem::Path(sheet(area, [1.0; 4]))));
            }
            group.mask = Some(Box::new(mask));
        }
        Some(AiItem::Group(group))
    };
    let all = node.children.iter().enumerate();
    all.rev().filter_map(item).collect()
}

/// The colour under the pattern `path`, where `below` is that shape filled with one: graphic
/// styles have such a pair. What blends in the pattern blends with that.
fn ground(below: &Node, path: &AiPath) -> Option<[f32; 4]> {
    let plain = |p: &AiPath| p.opacity == 1.0 && p.blend == BlendMode::Normal && !p.hidden;
    let other = below.path.as_ref().filter(|p| plain(p) && plain(path))?;
    let whole = below.effects.is_empty() && below.mask.is_none() && below.kind == Kind::Path;
    // (Another pattern is no colour.)
    let whole = whole && below.tilings.iter().all(Option::is_none);
    match other.paints.as_slice() {
        [
            Paint {
                kind: PaintKind::Fill(_),
                brush: Brush::Solid(color),
                opacity: 1.0,
                blend: BlendMode::Normal,
                ..
            },
        ] if whole && color[3] == 1.0 && other.subpaths == path.subpaths => Some(*color),
        _ => None,
    }
}

/// `item` without the groups in it that are around one thing only and do nothing to it: around
/// something with effects or a mask, or around another group that becomes a comp, where each
/// would be one more comp.
fn unwrapped(item: AiItem) -> AiItem {
    let AiItem::Group(mut group) = item else {
        return item;
    };
    let nothing = |g: &AiGroup| {
        g.opacity == 1.0 && g.blend == BlendMode::Normal && g.clip.is_none() && !g.is_picture()
    };
    let plain = nothing(&group);
    // (In an isolated group nothing is below that it could blend with.)
    let isolated = group.isolated;
    match group.items.as_mut_slice() {
        [AiItem::Group(inside)]
            if plain
                && (inside.is_picture() || crate::paste::has_layers(&inside.items))
                && !(isolated && inside.blend != BlendMode::Normal) =>
        {
            inside.name = group.name.take().or(inside.name.take());
            inside.hidden |= group.hidden;
            group.items.remove(0)
        }
        [AiItem::Group(inside)]
            if nothing(inside) && !inside.hidden && crate::paste::has_layers(&inside.items) =>
        {
            group.name = group.name.take().or(inside.name.take());
            group.items = std::mem::take(&mut inside.items);
            AiItem::Group(group)
        }
        _ => AiItem::Group(group),
    }
}

/// All of `area`, and a little around it, in `color`.
fn sheet(area: Rect, color: [f32; 4]) -> AiPath {
    let outline = bae_vector::path::from_bez_path(&area.inflate(1.0, 1.0).to_path(0.1));
    let mut path = AiPath::new(outline);
    path.paints.push(Paint {
        kind: PaintKind::Fill(FillRule::NonZero),
        brush: Brush::Solid(color),
        opacity: 1.0,
        blend: BlendMode::Normal,
        composite: Composite::Below,
    });
    path
}

/// Whether Illustrator has this blending mode.
pub(crate) fn blends_in_illustrator(mode: BlendMode) -> bool {
    look::BLENDS.contains(&mode)
}

/// A line of an object that is in comments, or one that is not.
fn bare(line: &str) -> &str {
    line.strip_prefix("%_").unwrap_or(line)
}

/// Reads past a dictionary in the comments of an object; the object's name, if it is in there.
fn dictionary<'t>(lines: &mut impl Iterator<Item = &'t str>, out: &mut Native) -> Option<String> {
    let mut name = None;
    let mut depth = 1;
    while depth > 0 {
        let line = bare(lines.next()?);
        let id = line
            .strip_prefix("/XMLUID : (")
            .and_then(|l| l.split_once(") ;"));
        name = name.or(id.and_then(|(id, _)| plain_name(id)));
        if line == "/Mask :" {
            let mut set = MaskSettings::default();
            set.read(lines, false);
            if !set.disabled {
                out.lack("an opacity mask");
            }
            continue;
        }
        // (`/Dictionary : /NotRecorded ,` begins one, too.)
        let opens = line.ends_with(" :") || id.is_none() && line.contains(" : ");
        depth += i32::from(opens) - i32::from(line.starts_with(';'));
    }
    name
}

/// What `item` covers, strokes included; `exact`: with the corners and ends of them.
pub(crate) fn extent(item: &AiItem, exact: bool) -> Option<Rect> {
    match item {
        AiItem::Group(g) if g.hidden => None,
        AiItem::Group(g) => {
            let inside = g.items.iter().map(|i| extent(i, exact)).fold(None, union);
            let clip = g.clip.as_deref().unwrap_or_default();
            let clip = clip.iter().map(curve_bounds).fold(None, union);
            let area = match (inside, clip) {
                (Some(a), Some(b)) => Some(a.intersect(b)),
                (a, _) => a,
            };
            let more = g.effects.iter().map(AiEffect::reach);
            area.map(|a| {
                more.fold(a, |a, [left, top, right, bottom]| {
                    Rect::new(a.x0 - left, a.y0 - top, a.x1 + right, a.y1 + bottom)
                })
            })
        }
        AiItem::Path(p) if !p.operators.is_empty() || p.repeater.is_some() => {
            let group = crate::doc::path_group(p);
            bae_vector::VectorScene::from_group(&group).bounds(true)
        }
        AiItem::Path(p) => {
            let all = p.subpaths.iter().map(curve_bounds).fold(None, union)?;
            if exact {
                let strokes = p.paints.iter().filter_map(|p| match &p.kind {
                    PaintKind::Stroke(s) => Some(s.to_kurbo()),
                    PaintKind::Fill(_) => None,
                });
                let drawn = strokes.flat_map(|s| {
                    let outline = move |path| {
                        let path = bae_vector::path::to_bez_path(path);
                        let line = kurbo::stroke(path, &s, &Default::default(), 0.1);
                        line.bounding_box()
                    };
                    p.subpaths.iter().map(outline)
                });
                return Some(drawn.fold(all, |a, b| a.union(b)));
            }
            let wide = p.paints.iter().filter_map(|p| match &p.kind {
                PaintKind::Stroke(s) => Some(s.width / 2.0),
                PaintKind::Fill(_) => None,
            });
            let wide = wide.fold(0.0, f64::max);
            Some(all.inflate(wide, wide))
        }
        AiItem::Text(t) if t.hidden => None,
        AiItem::Text(t) => {
            let [x, y] = t.position;
            let [wide, high] = t.scale.map(|v| v / 100.0);
            let turn =
                Affine::rotate(t.rotation.to_radians()) * Affine::scale_non_uniform(wide, high);
            Some(turn.transform_rect_bbox(text_area(t, exact)) + Vec2::new(x, y))
        }
        AiItem::Image(i) if i.hidden => None,
        AiItem::Image(i) => {
            let [w, h] = i.size.map(f64::from);
            Some(i.to_board.transform_rect_bbox(Rect::new(0.0, 0.0, w, h)))
        }
    }
}

/// About what a text covers in its own space: how wide its letters are only its font knows.
/// `whole`: surely all of it.
fn text_area(t: &AiText, whole: bool) -> Rect {
    let document = t.document.as_deref();
    let styles = || {
        document
            .into_iter()
            .flat_map(|d| d.runs.iter().map(|r| &r.style))
    };
    let size = styles().map(|s| s.font_size).fold(t.size, f64::max);
    if let Some(area) = t.path.as_ref().and_then(|on| curve_bounds(&on.path)) {
        return area.inflate(size, size);
    }
    if let Some([w, h]) = document.and_then(|d| d.box_size) {
        let more = if whole { size * 0.5 } else { 0.0 };
        return Rect::new(-w / 2.0, -h / 2.0, w / 2.0, h / 2.0).inflate(more, more);
    }
    let lines = || t.text.split(['\r', '\n']);
    let letters = lines().map(|l| l.chars().count()).max().unwrap_or(0) as f64;
    let more = lines().count().saturating_sub(1) as f64;
    if !whole {
        return Rect::new(0.0, -size, letters * size * 0.5, more * size * 1.2);
    }
    let all = || document.map(|d| &d.style).into_iter().chain(styles());
    let wide = all()
        .map(|s| s.horizontal_scale / 100.0)
        .fold(1.0, f64::max);
    let apart = all().map(|s| s.tracking / 1000.0).fold(0.0, f64::max);
    let step = all().filter_map(|s| s.leading).fold(size * 1.5, f64::max);
    let along = letters * size * (1.1 * wide + apart);
    let down = more * step;
    let vertical = document.is_some_and(|d| d.line_orientation == LineOrientation::Vertical);
    let justified = document.map_or(t.justification.as_str(), |d| &d.paragraph.justification);
    let (from, to) = match justified {
        "center" => (-along / 2.0, along / 2.0),
        "right" => (-along, 0.0),
        _ => (0.0, along),
    };
    let (from, to) = (from - size * 0.3, to + size * 0.3);
    if vertical {
        Rect::new(-down - size * 1.5, from, size * 1.5, to)
    } else {
        Rect::new(from, -size * 1.5, to, down + size * 0.7)
    }
}

fn curve_bounds(path: &BezierPath) -> Option<Rect> {
    (!path.vertices.is_empty()).then(|| bae_vector::path::to_bez_path(path).bounding_box())
}

pub(crate) fn shifted(item: &mut AiItem, by: Vec2) {
    let path = |p: &mut BezierPath| {
        for v in &mut p.vertices {
            *v = [v[0] + by.x, v[1] + by.y];
        }
    };
    match item {
        AiItem::Group(g) => {
            g.clip.iter_mut().flatten().for_each(path);
            g.items.iter_mut().for_each(|i| shifted(i, by));
            let masks = g.mask.iter_mut().flat_map(|m| &mut m.items);
            masks.for_each(|i| shifted(i, by));
        }
        AiItem::Path(p) => {
            p.subpaths.iter_mut().for_each(path);
            if let Some(r) = &mut p.repeater {
                r.anchor = [r.anchor[0] + by.x, r.anchor[1] + by.y];
            }
            for paint in &mut p.paints {
                if let Brush::Gradient(g) = &mut paint.brush {
                    // Its points are in the space its Scale and Rotation are of.
                    let by = (g.transform.inverse() * by.to_point()).to_vec2();
                    g.start += by;
                    g.end += by;
                }
            }
        }
        AiItem::Text(t) => t.position = [t.position[0] + by.x, t.position[1] + by.y],
        AiItem::Image(i) => i.to_board = Affine::translate(by) * i.to_board,
    }
}

/// `(text)` with its escapes.
fn quoted(s: &str) -> Option<String> {
    let s = s.trim().strip_prefix('(')?.strip_suffix(')')?;
    Some(
        s.replace("\\(", "(")
            .replace("\\)", ")")
            .replace("\\\\", "\\"),
    )
}

/// The name an object has in the Layers panel, from its identifier: `_` for a space, `_x5F_`
/// for a character an identifier cannot have, and a long number where another object has the
/// same.
fn plain_name(id: &str) -> Option<String> {
    let mut id = id;
    if let Some((name, number)) = id.strip_suffix('_').and_then(|s| s.rsplit_once('_'))
        && number.len() > 20
        && number.bytes().all(|b| b.is_ascii_digit())
    {
        id = name;
    }
    let mut out = String::with_capacity(id.len());
    let mut rest = id;
    while let Some(at) = rest.find('_') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let code = rest.strip_prefix('x').and_then(|r| r.split_once('_'));
        let char = code.and_then(|(hex, after)| {
            let c = u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)?;
            Some((c, after))
        });
        match char {
            Some((c, after)) => {
                out.push(c);
                rest = after;
            }
            None => out.push(' '),
        }
    }
    out.push_str(rest);
    let out = out.trim();
    (!out.is_empty()).then(|| out.to_owned())
}

/// Reads the artboards from the document's settings: the last list of them (an earlier one is
/// the clipboard's own page).
#[derive(Default)]
struct Boards {
    pair: Option<[f64; 2]>,
    corners: [Option<[f64; 2]>; 2],
    name: Option<String>,
    id: Option<String>,
    found: Vec<Board>,
}

impl Boards {
    fn line(&mut self, line: &str, out: &mut Vec<Board>) {
        let line = line.strip_prefix('_').unwrap_or(line).trim();
        if let Some(pair) = line.strip_suffix(" /RealPointRelToROrigin") {
            let mut n = pair.split(' ').filter_map(|v| v.parse().ok());
            self.pair = n.next().zip(n.next()).map(|(x, y): (f64, f64)| [x, -y]);
        } else if line == "(PositionPoint1) ," {
            self.corners[0] = self.pair.take();
        } else if line == "(PositionPoint2) ," {
            self.corners[1] = self.pair.take();
        } else if let Some(name) = line.strip_suffix(" /UnicodeString (Name) ,") {
            self.name = quoted(name);
        } else if let Some(id) = line.strip_suffix(" /String (ArtboardUUID) ,") {
            self.id = quoted(id);
        } else if line == "; ," {
            // An artboard's own list ends here; what it says comes in any order.
            let (name, id) = (self.name.take(), self.id.take());
            if let [Some(a), Some(b)] = std::mem::take(&mut self.corners) {
                self.found.push(Board {
                    name: name.unwrap_or_default(),
                    rect: Rect::new(a[0], a[1], b[0], b[1]).abs(),
                    id: id.unwrap_or_default(),
                });
            }
        } else if line.ends_with("(ArtboardArray) ,") && !self.found.is_empty() {
            *out = std::mem::take(&mut self.found);
        }
    }
}

// ---------------------------------------------------------------- with the PDF

/// A group of the PDF an object is in: a clip, or a transparency group.
#[derive(Clone)]
struct Wrapper {
    id: usize,
    group: AiGroup,
}

struct Leaf {
    item: AiItem,
    /// The outermost first.
    within: Vec<Wrapper>,
}

/// How far coordinates of the two can be apart, in points (the PDF rounds them).
const NEAR: f64 = 0.02;

fn near(a: Rect, b: Rect) -> bool {
    (a.x0 - b.x0).abs() < NEAR
        && (a.y0 - b.y0).abs() < NEAR
        && (a.x1 - b.x1).abs() < NEAR
        && (a.y1 - b.y1).abs() < NEAR
}

/// Gives what the PDF `doc` draws the tree of objects and the names it has in Illustrator.
/// Returns the artboards on `doc`'s page. `None`, and nothing changes, where the two do not
/// go together.
pub(crate) fn arrange(native: &Native, doc: &mut AiDocument) -> Option<Vec<Board>> {
    let [page] = doc.artboards.as_mut_slice() else {
        return None;
    };
    let mut ids = 0;
    let mut leaves = Vec::new();
    for layer in page.layers.iter().rev() {
        flatten(&layer.items, &mut Vec::new(), &mut ids, &mut leaves);
    }
    let mut objects = Vec::new();
    for layer in &native.layers {
        list(layer, &mut objects);
    }
    let shapes: Vec<Option<Rect>> = leaves.iter().map(|l| outline(&l.item)).collect();
    let shift = shift(&objects, &shapes);
    let given = assign(&objects, &leaves, &shapes, shift.unwrap_or_default())?;
    // Each object's leaves, in order.
    let mut leaves = leaves.into_iter();
    let mut parts: Vec<Vec<Leaf>> = (given.iter())
        .map(|n| leaves.by_ref().take(*n).collect())
        .collect();
    parts.reverse();
    let layers = (native.layers.iter())
        .map(|layer| {
            let mut out = AiLayer::new(layer.name.clone().unwrap_or_else(|| "Layer".into()));
            out.items = children(layer, &mut parts, &[]);
            out
        })
        .filter(|l| !l.items.is_empty());
    let mut layers: Vec<AiLayer> = layers.collect();
    layers.reverse();
    page.layers = layers;
    let shift = shift?;
    let boards = native.boards.iter().map(|b| Board {
        name: b.name.clone(),
        rect: b.rect + bae_vector::kurbo::Vec2::from(shift),
        id: b.id.clone(),
    });
    Some(boards.collect())
}

/// The objects that draw something, lowest first.
fn list<'n>(node: &'n Node, out: &mut Vec<&'n Node>) {
    match node.kind {
        _ if node.hidden || node.path.as_ref().is_some_and(|p| p.hidden) => {}
        // (The PDF reader leaves images out.)
        Kind::Other if node.image.is_some() => {}
        Kind::Group | Kind::Clip => node.children.iter().for_each(|c| list(c, out)),
        _ => out.push(node),
    }
}

fn flatten(items: &[AiItem], within: &mut Vec<Wrapper>, ids: &mut usize, out: &mut Vec<Leaf>) {
    for item in items.iter().rev() {
        match item {
            AiItem::Group(g) => {
                *ids += 1;
                within.push(Wrapper {
                    id: *ids,
                    group: AiGroup {
                        items: Vec::new(),
                        ..g.clone()
                    },
                });
                flatten(&g.items, within, ids, out);
                within.pop();
            }
            item => out.push(Leaf {
                item: item.clone(),
                within: within.clone(),
            }),
        }
    }
}

/// The bounds of a path's points.
fn outline(item: &AiItem) -> Option<Rect> {
    let AiItem::Path(p) = item else { return None };
    let all = p.subpaths.iter().map(|s| bounds(&s.vertices));
    all.fold(None, union)
}

/// From Illustrator's document to the PDF's page: what most paths agree on.
fn shift(objects: &[&Node], shapes: &[Option<Rect>]) -> Option<(f64, f64)> {
    let mut votes: Vec<((f64, f64), usize)> = Vec::new();
    let paths = objects.iter().filter(|o| o.kind == Kind::Path);
    for a in paths.filter_map(|o| o.bounds).take(64) {
        for b in shapes.iter().flatten().take(4096) {
            if (a.width() - b.width()).abs() > NEAR || (a.height() - b.height()).abs() > NEAR {
                continue;
            }
            let at = (b.x0 - a.x0, b.y0 - a.y0);
            let same = |v: &(f64, f64)| (v.0 - at.0).abs() < NEAR && (v.1 - at.1).abs() < NEAR;
            match votes.iter_mut().find(|(v, _)| same(v)) {
                Some((_, n)) => *n += 1,
                None => votes.push((at, 1)),
            }
        }
    }
    votes.into_iter().max_by_key(|(_, n)| *n).map(|(at, _)| at)
}

/// How many of the PDF's leaves each object is, in order: a path the one with its outline
/// (and further paints of it), a text the next text; what lies between belongs to an object
/// that has no outline to go by. `None` where most paths have no counterpart.
fn assign(
    objects: &[&Node],
    leaves: &[Leaf],
    shapes: &[Option<Rect>],
    shift: (f64, f64),
) -> Option<Vec<usize>> {
    let by = bae_vector::kurbo::Vec2::from(shift);
    let place = |i: usize| objects.get(i)?.bounds.map(|b| b + by);
    let mut given = vec![0; objects.len()];
    let (mut at, mut found, mut paths) = (0, 0, 0);
    // The last object still without a leaf that can take what is left over.
    let mut open = None;
    for (i, o) in objects.iter().enumerate() {
        let next = match o.kind {
            Kind::Path => {
                paths += 1;
                let want = place(i)?;
                (at..leaves.len()).find(|&j| shapes[j].is_some_and(|b| near(b, want)))
            }
            Kind::Text => {
                let text = |l: &Leaf| matches!(l.item, AiItem::Text(_));
                leaves.get(at).is_some_and(text).then_some(at)
            }
            _ => None,
        };
        let Some(j) = next else {
            open = Some(i);
            continue;
        };
        if j > at {
            given[open.unwrap_or(i)] += j - at;
        }
        given[i] += 1;
        at = j + 1;
        if o.kind == Kind::Path {
            found += 1;
            let want = place(i)?;
            let twin = place(i + 1).is_some_and(|b| near(b, want));
            while !twin && at < leaves.len() && shapes[at].is_some_and(|b| near(b, want)) {
                given[i] += 1;
                at += 1;
            }
        }
        open = None;
    }
    if found * 2 < paths || objects.is_empty() {
        return None;
    }
    given[open.unwrap_or(objects.len() - 1)] += leaves.len() - at;
    Some(given)
}

/// What `node`'s children are, topmost first. `known`: the PDF's groups that are groups of the
/// tree already.
fn children(node: &Node, parts: &mut Vec<Vec<Leaf>>, known: &[usize]) -> Vec<AiItem> {
    let mut out = Vec::new();
    for child in &node.children {
        match child.kind {
            Kind::Group | Kind::Clip => out.extend(group(child, parts, known)),
            _ => {
                let leaves = parts.pop().unwrap_or_default();
                let mut items = rebuild(leaves, known);
                match items.as_mut_slice() {
                    [] => {}
                    [AiItem::Path(p)] => p.name.clone_from(&child.name),
                    [AiItem::Text(t)] => t.name.clone_from(&child.name),
                    [AiItem::Group(g)] => g.name.clone_from(&child.name),
                    _ => {
                        let mut g = AiGroup::new(child.name.clone());
                        g.items = std::mem::take(&mut items);
                        g.items.reverse();
                        items.push(AiItem::Group(g));
                    }
                }
                out.extend(items);
            }
        }
    }
    out.reverse();
    out
}

fn group(node: &Node, parts: &mut Vec<Vec<Leaf>>, known: &[usize]) -> Option<AiItem> {
    let mut objects = Vec::new();
    node.children.iter().for_each(|c| list(c, &mut objects));
    let inside = parts.iter().rev().take(objects.len()).flatten();
    let first = inside.clone().next()?;
    let mut out = AiGroup::new(node.name.clone());
    // The PDF's groups around all of it: its clip, and its transparency.
    let mut known = known.to_vec();
    let around = first.within.iter().filter(|w| !known.contains(&w.id));
    let around = around
        .take_while(|w| (inside.clone()).all(|l| l.within.iter().any(|other| other.id == w.id)));
    let around: Vec<Wrapper> = around.cloned().collect();
    for w in around {
        let clips = w.group.clip.is_some();
        if clips && node.kind == Kind::Clip && out.clip.is_none() {
            out.clip = w.group.clip;
        } else if !clips && node.opacity != 1.0 && out.opacity == 1.0 {
            (out.opacity, out.blend) = (w.group.opacity, w.group.blend);
        } else {
            continue;
        }
        known.push(w.id);
    }
    out.items = children(node, parts, &known);
    (!out.items.is_empty()).then_some(AiItem::Group(out))
}

/// The items of `leaves`, lowest first, in the groups the PDF has them in, but `known`.
fn rebuild(leaves: Vec<Leaf>, known: &[usize]) -> Vec<AiItem> {
    let mut out = Vec::new();
    let mut leaves = leaves.into_iter().peekable();
    let outer = |l: &Leaf| l.within.iter().find(|w| !known.contains(&w.id)).cloned();
    while let Some(leaf) = leaves.next() {
        let Some(w) = outer(&leaf) else {
            out.push(leaf.item);
            continue;
        };
        let mut inside = vec![leaf];
        while let Some(l) = leaves.next_if(|l| outer(l).is_some_and(|o| o.id == w.id)) {
            inside.push(l);
        }
        let known = [known, &[w.id]].concat();
        let mut g = w.group;
        g.items = rebuild(inside, &known);
        g.items.reverse();
        out.push(AiItem::Group(g));
    }
    out
}
