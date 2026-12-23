//! Illustrator's own data beside the PDF it copies (and inside a .ai file): what the PDF does
//! not say. Only the tree of objects is read, with their names, and the artboards; how they
//! look is the PDF's, which has every effect and brush drawn out.
//!
//! The data are text in the operators of the published Illustrator format, compressed (zlib
//! until Illustrator 2023, zstd since): `u … U` a group, `q … Q` a clip group (its path ends in
//! `W`), `*u … *U` a compound path, `m L C V Y` a path that `f s b n` … end, `%AI5_BeginLayer`
//! a layer. An object's name follows it. Lowest object first.

use bae_vector::kurbo::Rect;

use crate::doc::{AiDocument, AiGroup, AiItem, AiLayer};

/// Coordinates here are y down, as everywhere in this crate.
#[derive(Debug, Default)]
pub(crate) struct Native {
    pub boards: Vec<Board>,
    /// The layers, lowest first.
    layers: Vec<Node>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Board {
    pub name: String,
    pub rect: Rect,
}

#[derive(Debug, Default)]
struct Node {
    kind: Kind,
    name: Option<String>,
    /// Of a path's points; of a clip group's path.
    bounds: Option<Rect>,
    opacity: f64,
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

/// Reads the native data; `None` when it is another format.
pub(crate) fn read(data: &[u8]) -> Option<Native> {
    let text = unpack(data)?;
    let text = String::from_utf8_lossy(&text);
    let mut lines = text.split(['\r', '\n']).map(str::trim_end);
    let mut out = Native::default();
    let mut boards = Boards::default();
    // What is open, the outermost first; [0] holds the layers.
    let mut open = vec![Node::default()];
    let mut path: Vec<[f64; 2]> = Vec::new();
    let mut clipping = false;
    while let Some(line) = lines.next() {
        if let Some(rest) = line.strip_prefix('%') {
            match rest {
                "AI5_BeginLayer" => open.push(Node::default()),
                "AI5_EndLayer--" => close(&mut open),
                "AI5_BeginRaster" => {
                    add(&mut open, Kind::Other, None);
                    lines.by_ref().find(|l| *l == "%AI5_EndRaster");
                }
                _ if open.len() == 1 => boards.line(rest, &mut out.boards),
                // The name of the object just ended; a layer's own is in its `Ln`.
                _ => {
                    if let Some(id) = rest.strip_prefix("_/XMLUID : (")
                        && let Some((id, _)) = id.split_once(") ; (AI10_ArtUID)")
                        && let Some(last) = open.last_mut().and_then(|n| n.children.last_mut())
                    {
                        last.name = plain_name(id);
                    }
                }
            }
            continue;
        }
        if open.len() == 1 {
            continue;
        }
        match line {
            "u" => open.push(Node::default()),
            "*u" => open.push(Node {
                kind: Kind::Compound,
                ..Node::default()
            }),
            "q" => open.push(Node {
                kind: Kind::Clip,
                ..Node::default()
            }),
            "U" | "*U" | "Q" => close(&mut open),
            "/AI11Text :" => {
                add(&mut open, Kind::Text, None);
                lines.by_ref().find(|l| *l == ";");
            }
            "/SymbolInstance :" => {
                add(&mut open, Kind::Other, None);
                lines.by_ref().find(|l| *l == ";");
            }
            "W" | "W*" => clipping = true,
            _ => {
                let (args, op) = line.rsplit_once(' ').unwrap_or(("", line));
                match op {
                    "m" | "L" | "l" | "C" | "c" | "V" | "v" | "Y" | "y" => {
                        let mut n = args.split(' ').rev().filter_map(|a| a.parse::<f64>().ok());
                        if let (Some(y), Some(x)) = (n.next(), n.next()) {
                            path.push([x, -y]);
                        }
                    }
                    "f" | "F" | "s" | "S" | "b" | "B" | "n" | "N" => {
                        let bounds = bounds(&path);
                        path.clear();
                        let clips = std::mem::take(&mut clipping);
                        match open.last_mut() {
                            Some(top) if clips && top.kind != Kind::Compound => top.bounds = bounds,
                            // A compound clipping path is in the clip group's compound.
                            Some(_) if clips => {
                                let mut above = open.iter_mut().rev();
                                if let Some(clip) = above.find(|n| n.kind == Kind::Clip) {
                                    clip.bounds = union(clip.bounds, bounds);
                                }
                            }
                            Some(top) if top.kind == Kind::Compound => {
                                top.bounds = union(top.bounds, bounds);
                            }
                            _ if bounds.is_some() && !matches!(op, "n" | "N") => {
                                add(&mut open, Kind::Path, bounds);
                            }
                            _ => {}
                        }
                    }
                    // A guide; nothing is drawn.
                    "*" => path.clear(),
                    "Ln" => {
                        if let (Some(layer), Some(name)) = (open.last_mut(), quoted(args)) {
                            layer.name = Some(name);
                        }
                    }
                    // The object's opacity comes after it; before a path's points it is the
                    // next path's, which the PDF has.
                    "Xy" => {
                        let last = open.last_mut().and_then(|n| n.children.last_mut());
                        if let Some(last) = last
                            && matches!(last.kind, Kind::Group | Kind::Clip)
                            && last.opacity == 0.0
                            && let Some(v) = args.split(' ').nth(1).and_then(|v| v.parse().ok())
                        {
                            last.opacity = v;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    while open.len() > 1 {
        close(&mut open);
    }
    out.layers = open.pop()?.children;
    (!out.layers.is_empty()).then_some(out)
}

fn add(open: &mut [Node], kind: Kind, bounds: Option<Rect>) {
    if let Some(top) = open.last_mut() {
        top.children.push(Node {
            kind,
            bounds,
            ..Node::default()
        });
    }
}

/// Ends the innermost open object. Something ended more often than begun is ignored.
fn close(open: &mut Vec<Node>) {
    if open.len() < 2 {
        return;
    }
    let mut node = open.pop().expect("two are open");
    if node.kind == Kind::Compound {
        node.kind = Kind::Path;
        // (Of a clipping path nothing is left.)
        if node.bounds.is_none() {
            return;
        }
    }
    open.last_mut().expect("one is open").children.push(node);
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
