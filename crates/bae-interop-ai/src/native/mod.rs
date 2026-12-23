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

mod look;

use bae_model::BezierPath;
use bae_vector::kurbo::{Rect, Shape, Vec2};
use bae_vector::{BlendMode, Brush, PaintKind};

use crate::doc::{AiDocument, AiGroup, AiItem, AiLayer, AiPath, Artboard};
use look::{Look, Setup, numbers};

/// Coordinates here are y down, as everywhere in this crate.
#[derive(Debug, Default)]
pub(crate) struct Native {
    pub boards: Vec<Board>,
    /// The layers, lowest first.
    layers: Vec<Node>,
    /// The first thing whose look the data do not say (or this module does not read).
    lacks: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Board {
    pub name: String,
    pub rect: Rect,
}

#[derive(Debug)]
struct Node {
    kind: Kind,
    name: Option<String>,
    /// Of a path's points; of a clip group's path.
    bounds: Option<Rect>,
    /// A path with its look.
    path: Option<AiPath>,
    /// A clip group's path.
    clip: Vec<BezierPath>,
    opacity: f64,
    blend: BlendMode,
    hidden: bool,
    children: Vec<Node>,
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

const MAX_SIZE: usize = 1 << 30;

/// Groups in groups deeper than this belong to the one at this depth: whoever nests deeper
/// than that gets one layer for it, and nothing that follows them runs out of stack.
const MAX_DEPTH: usize = 24;

/// The uncompressed text of `data`.
fn unpack(data: &[u8]) -> Option<Vec<u8>> {
    use std::io::Read;
    let after = |mark: &[u8]| {
        let head = &data[..data.len().min(4096)];
        let at = head.windows(mark.len()).position(|w| w == mark)?;
        Some(&data[at + mark.len()..])
    };
    let mut out = Vec::new();
    if let Some(packed) = after(b"%AI24_ZStandard_Data") {
        let packed = &packed[packed.windows(4).position(|w| w == b"\x28\xb5\x2f\xfd")?..];
        let mut reader = ruzstd::decoding::StreamingDecoder::new(packed).ok()?;
        (&mut reader)
            .take(MAX_SIZE as u64)
            .read_to_end(&mut out)
            .ok()?;
    } else if let Some(packed) = after(b"%AI12_CompressedData") {
        let reader = flate2::read::ZlibDecoder::new(packed);
        reader.take(MAX_SIZE as u64).read_to_end(&mut out).ok()?;
    } else {
        return after(b"%!PS-Adobe").map(|_| data.to_vec());
    }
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
            clip: Vec::new(),
            opacity: 1.0,
            blend: BlendMode::Normal,
            hidden: false,
            children: Vec::new(),
        }
    }
}

/// Reads the native data; `None` when it is another format.
pub(crate) fn read(data: &[u8]) -> Option<Native> {
    let text = unpack(data)?;
    let text = String::from_utf8_lossy(&text);
    let mut lines = text.split(['\r', '\n']).map(str::trim_end);
    let mut out = Native::default();
    let mut boards = Boards::default();
    let mut setup = Setup::default();
    let mut look = Look::default();
    // What is open, the outermost first; [0] holds the layers.
    let mut open = vec![Node::default()];
    let mut pen = Pen::default();
    let mut clipping = false;
    // How many groups are open beyond MAX_DEPTH.
    let mut deeper = 0;
    // The object that ended last: may have its name still to come, and, a group, its opacity.
    let (mut unnamed, mut unpainted) = (false, false);
    while let Some(line) = lines.next() {
        if let Some(rest) = line.strip_prefix('%') {
            match rest {
                "AI5_BeginLayer" => {
                    if open.len() == 1 && out.layers.is_empty() {
                        setup.read_profile(&text);
                    }
                    open.push(Node::default());
                }
                "AI5_EndLayer--" => {
                    deeper = 0;
                    unnamed = close(&mut open);
                    unpainted = false;
                }
                "AI5_BeginRaster" => {
                    add(&mut open, Kind::Other);
                    (unnamed, unpainted) = (true, false);
                    out.lack("an image");
                    lines.by_ref().find(|l| *l == "%AI5_EndRaster");
                }
                _ if open.len() == 1 => {
                    setup.comment(rest);
                    boards.line(rest, &mut out.boards);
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
                unnamed = close(&mut open);
                unpainted = unnamed && line != "*U";
                continue;
            }
            "/AI11Text :" | "/SymbolInstance :" => {
                let (kind, what) = match line {
                    "/AI11Text :" => (Kind::Text, "text"),
                    _ => (Kind::Other, "a symbol"),
                };
                add(&mut open, kind);
                out.lack(what);
                (unnamed, unpainted) = (true, false);
                lines.by_ref().find(|l| *l == ";");
                continue;
            }
            "W" | "W*" => {
                clipping = true;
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
                (unnamed, unpainted) = (false, false);
                let clips = std::mem::take(&mut clipping);
                let bounds = bounds(&path.vertices);
                let shown = bounds.is_some() && !matches!(op, "n" | "N");
                if clips {
                    if shown {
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
                    }
                    continue;
                }
                if !shown {
                    continue;
                }
                let drawn = look.paint(vec![path], op, &setup);
                if drawn.is_none() {
                    out.lack("a pattern or a colour of another kind");
                }
                let compound = open.last_mut().filter(|n| n.kind == Kind::Compound);
                let Some(top) = compound else {
                    add(&mut open, Kind::Path);
                    let new = open.last_mut().and_then(|n| n.children.last_mut());
                    let new = new.expect("just added");
                    (new.bounds, new.path) = (bounds, drawn);
                    unnamed = true;
                    continue;
                };
                // All its paths look like the last one.
                let before = top.path.take().map_or(Vec::new(), |p| p.subpaths);
                top.bounds = union(top.bounds, bounds);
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
                // with 9 for a group like any other.
                let group = match op {
                    "Xy" => true,
                    "XW" => !args.starts_with('9'),
                    _ => false,
                };
                if op == "XW" || group {
                    let last = open.last_mut().and_then(|n| n.children.last_mut());
                    if let Some(last) = last.filter(|_| unpainted && group) {
                        (last.opacity, last.blend) = (look.opacity, look.blend);
                    }
                    unpainted = false;
                }
            }
        }
    }
    while open.len() > 1 {
        close(&mut open);
    }
    if !setup.colors_known() {
        out.lack("the colour profile");
    }
    out.layers = open.pop()?.children;
    (!out.layers.is_empty()).then_some(out)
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
        // (Of a clipping path nothing is left.)
        if node.bounds.is_none() {
            return false;
        }
    }
    open.last_mut().expect("one is open").children.push(node);
    true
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

impl Native {
    fn lack(&mut self, what: &str) {
        self.lacks.get_or_insert_with(|| what.to_owned());
    }

    /// Why there is no [`Native::document`].
    pub fn lacks(&self) -> Option<&str> {
        self.lacks.as_deref()
    }

    /// The artwork and the artboards on its page, a rectangle around it. `None` where the
    /// data do not say how all of it looks.
    pub fn document(&self) -> Option<(AiDocument, Vec<Board>)> {
        if self.lacks.is_some() {
            return None;
        }
        let mut layers = Vec::new();
        for node in self.layers.iter().rev() {
            let mut layer = AiLayer::new(node.name.clone().unwrap_or_else(|| "Layer".into()));
            layer.items = items(node);
            if !layer.items.is_empty() {
                layers.push(layer);
            }
        }
        let all = layers.iter().flat_map(|l| &l.items).map(extent);
        let page = all.fold(None, union)?;
        let by = Vec2::new(-page.x0, -page.y0);
        let items = layers.iter_mut().flat_map(|l| &mut l.items);
        items.for_each(|i| shifted(i, by));
        let mut board = Artboard::new("", [page.width(), page.height()]);
        board.layers = layers;
        let doc = AiDocument {
            artboards: vec![board],
            ..AiDocument::default()
        };
        let boards = self.boards.iter().map(|b| Board {
            name: b.name.clone(),
            rect: b.rect + by,
        });
        Some((doc, boards.collect()))
    }
}

/// What is in `node`, topmost first.
fn items(node: &Node) -> Vec<AiItem> {
    let item = |n: &Node| match n.kind {
        Kind::Group | Kind::Clip => {
            let mut group = AiGroup::new(n.name.clone());
            group.opacity = n.opacity;
            group.blend = n.blend;
            group.hidden = n.hidden;
            group.clip = (n.kind == Kind::Clip).then(|| n.clip.clone());
            group.items = items(n);
            (!group.items.is_empty()).then_some(AiItem::Group(group))
        }
        _ => {
            let mut path = n.path.clone()?;
            path.name.clone_from(&n.name);
            Some(AiItem::Path(path))
        }
    };
    node.children.iter().rev().filter_map(item).collect()
}

/// What `item` covers, strokes included.
fn extent(item: &AiItem) -> Option<Rect> {
    match item {
        AiItem::Group(g) if g.hidden => None,
        AiItem::Group(g) => {
            let inside = g.items.iter().map(extent).fold(None, union);
            let clip = g.clip.as_deref().unwrap_or_default();
            let clip = clip.iter().map(curve_bounds).fold(None, union);
            match (inside, clip) {
                (Some(a), Some(b)) => Some(a.intersect(b)),
                (a, _) => a,
            }
        }
        AiItem::Path(p) => {
            let all = p.subpaths.iter().map(curve_bounds).fold(None, union)?;
            let wide = p.paints.iter().filter_map(|p| match &p.kind {
                PaintKind::Stroke(s) => Some(s.width / 2.0),
                PaintKind::Fill(_) => None,
            });
            let wide = wide.fold(0.0, f64::max);
            Some(all.inflate(wide, wide))
        }
        AiItem::Text(_) => None,
    }
}

fn curve_bounds(path: &BezierPath) -> Option<Rect> {
    (!path.vertices.is_empty()).then(|| bae_vector::path::to_bez_path(path).bounding_box())
}

fn shifted(item: &mut AiItem, by: Vec2) {
    let path = |p: &mut BezierPath| {
        for v in &mut p.vertices {
            *v = [v[0] + by.x, v[1] + by.y];
        }
    };
    match item {
        AiItem::Group(g) => {
            g.clip.iter_mut().flatten().for_each(path);
            g.items.iter_mut().for_each(|i| shifted(i, by));
        }
        AiItem::Path(p) => {
            p.subpaths.iter_mut().for_each(path);
            for paint in &mut p.paints {
                if let Brush::Gradient(g) = &mut paint.brush {
                    // Its points are in the space its Scale and Rotation are of.
                    let by = (g.transform.inverse() * by.to_point()).to_vec2();
                    g.start += by;
                    g.end += by;
                }
            }
        }
        AiItem::Text(_) => {}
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
        } else if line == "(IsArtboardLocked) ," || line.ends_with("(IsArtboardLocked) ,") {
            if let [Some(a), Some(b)] = std::mem::take(&mut self.corners) {
                self.found.push(Board {
                    name: self.name.take().unwrap_or_default(),
                    rect: Rect::new(a[0], a[1], b[0], b[1]).abs(),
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
    });
    Some(boards.collect())
}

/// The objects that draw something, lowest first.
fn list<'n>(node: &'n Node, out: &mut Vec<&'n Node>) {
    match node.kind {
        _ if node.hidden || node.path.as_ref().is_some_and(|p| p.hidden) => {}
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
