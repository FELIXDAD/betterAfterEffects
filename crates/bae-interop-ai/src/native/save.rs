//! A drawing as Illustrator's own data again. The data it was opened from are read once more: what
//! is still as it was is written as it was, byte for byte, whatever is in it. What was changed is
//! written anew, and of that only what changed: a group that got another object keeps the others.
//!
//! The data say of every object only what is another than of the one before it (`1 w`, `0 Xw`).
//! [`Lines`] follows both: what was so where an object stood, and what is so where it is
//! written now; what differs is said before it.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use bae_draw::effects::Set;
use bae_draw::place::{self, Placed};
use bae_draw::scene::{Painter, Sources};
use bae_draw::{effects, look, query, shape};
use bae_interop_ae::{IllustratorText, TextOnPath};
use bae_model::making::{create, ensure_folder};
use bae_model::outline::{Anchor, Contour};
use bae_model::{AuthorId, PrimPath, PrimType, PrimView, Stage, TextDocument, Value};
use bae_vector::kurbo::{
    Affine, BezPath, CubicBez, ParamCurveArclen as _, Point, Shape as _, Vec2,
};
use bae_vector::scene::{DrawItem, ImageDraw};
use bae_vector::{Brush, FillRule, Gradient, GradientKind, LineCap, LineJoin, StrokeStyle};

use super::appearance::{self, Item, Looks};
use super::drawing::{self, OpenedDrawing, Ranges};
use super::engine::Engine;
use super::image;
use super::look::{BLENDS, Ink, Ramp, UP};
use super::moved::{Move, TextAt};
use super::palette;
use super::parts::{self, Part, PartKind};
use super::quoted;
use super::ramps::{self, Ramps};
use super::setup::Setup;
use super::write::{self, Ids, number, string};
use crate::import::blend_token;

mod brushes;
mod patterns;
mod styles;
pub(super) mod symbols;

/// A drawing as data for an .ai file.
#[derive(Debug)]
pub struct SavedDrawing {
    /// Illustrator's own data, not packed.
    pub data: Vec<u8>,
    /// What is not in them as it is in the drawing, each once.
    pub lost: Vec<Lost>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Lost {
    pub what: LostKind,
    /// The object's name, if it has one.
    pub object: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LostKind {
    /// It is where it was, and says what it said.
    Text,
    /// It is as it was: a picture, a symbol, an effect that was moved or made anew.
    Placed,
    /// It is grey.
    Paint,
    /// It has no arrowheads, uneven width or brush.
    Stroke,
    /// A group's own fills and strokes are not there.
    Look,
    Mask,
    /// It has no effect any more: only paths can be written with one. Or what it draws could not
    /// be made.
    Effect,
    /// A blend, a repeat or an envelope: all that is seen of it is there, as objects of their own.
    Made,
    /// Artboards, units, bleed or resolution are as they were.
    Document,
}

/// `drawing` in a copy of `stage` where the blends, repeats and envelopes BAI makes are groups of all
/// that is seen of them, and which these were; and patterns of bricks or hexagons plain ones of
/// larger pieces, which look the same. `None`: it has none.
pub(crate) fn without_made(stage: &Stage, drawing: &PrimPath) -> Option<(Stage, Vec<Lost>)> {
    let (mut found, mut tiled) = (Vec::new(), Vec::new());
    let mut open = vec![drawing.clone()];
    while let Some(path) = open.pop() {
        if let Some(view) = stage.prim(&path) {
            if bae_draw::made::Made::of(&view).is_some() {
                found.push(path.clone());
            }
            let kind = view.value("tile_type").and_then(Value::as_str);
            if kind.is_some_and(|kind| kind != "grid") {
                tiled.push(path.clone());
            }
        }
        open.extend(stage.children(&path));
    }
    if found.is_empty() && tiled.is_empty() {
        return None;
    }
    let lost = found.iter().map(|path| Lost {
        what: LostKind::Made,
        object: (stage.prim(path)).and_then(|v| name(&v).map(str::to_owned)),
    });
    let lost = lost.collect();
    let mut copy = stage.reading_copy();
    let author = AuthorId::new("user:file").ok()?;
    // (Those in others first: of what these make they are a part.)
    found.sort_by_key(|path| std::cmp::Reverse(path.as_str().len()));
    let expand = |tx: &mut bae_model::Transaction<'_>| {
        let mut all = found.iter();
        all.try_for_each(|path| bae_draw::commands::expand_made(tx, path))?;
        let mut all = tiled.iter();
        all.try_for_each(|path| bae_draw::commands::plain_pattern(tx, path))
    };
    copy.preview(&author, &|_| true, expand).ok()?;
    Some((copy, lost))
}

/// `drawing` with what was not changed since it was opened from `data`, Illustrator's own,
/// unpacked. `Err`: why not.
pub(crate) fn save(
    stage: &Stage,
    drawing: &PrimPath,
    sources: &dyn Sources,
    data: Vec<u8>,
) -> Result<SavedDrawing, &'static str> {
    let cut = parts::cut(&data).ok_or("its data are of another kind")?;
    // (What is in its pictures is not compared.)
    let (opened, ranges) = drawing::read(&data, &cut, false);
    let was = Was::new(opened, &cut.layers, ranges, &data).ok_or("it cannot be opened again")?;
    // The names that are in the data already.
    let mut names = Ids::default();
    let mark = b"/XMLUID : (".as_slice();
    let mut at = 0;
    while let Some(found) = parts::find(&data, at, mark) {
        at = found + mark.len();
        let end = data[at..].iter().position(|b| *b == b')');
        let id = &data[at..end.map_or(at, |end| at + end)];
        names.taken(&String::from_utf8_lossy(id));
    }
    let setup = |stage: &Stage, drawing: &PrimPath| {
        Setup::of(stage, drawing).ok_or("there is no such drawing")
    };
    let before = setup(&was.stage, &was.drawing)?;
    let now = setup(stage, drawing)?;
    let mut head = now.write(&before, &data[cut.head.clone()]);
    head.reserve_exact(data.len() - cut.head.len() + (data.len() >> 6));
    let document = (now != before && !now.is_said_in(&head)).then_some(Lost {
        what: LostKind::Document,
        object: None,
    });
    let (head_text, _) = image::split(&data[cut.head.clone()]);
    let mut out = Save {
        brushes: brushes::all(stage, drawing, &was),
        patterns: patterns::all(stage, drawing, &was),
        styles: styles::all(stage, drawing, &was),
        arrows: symbols::arrows(stage, drawing),
        painter: Painter::new(stage, drawing, sources),
        stage,
        sources,
        cmyk: was.cmyk,
        data: &data,
        was: Rc::new(was),
        out: head,
        now: Lines::default(),
        names,
        lost: document.into_iter().collect(),
        ruler: super::look::ruler(&String::from_utf8_lossy(&data[cut.head.clone()])),
        texts: None,
        drawn_texts: None,
        first_texts: Vec::new(),
        page: None,
        ramps: Ramps::of(&mut drawing::setup_of(&head_text)),
        looks: Looks::of(&head_text),
        bare: false,
    };
    out.page = out.ruler.or_else(|| super::setup::page(&out.out));
    let head_long = out.out.len();
    let layers = query::layers(stage, drawing);
    // (A file without layers has got an empty one: that is no change.)
    let nothing = layers
        .first()
        .is_none_or(|l| query::artwork(stage, l).is_empty());
    if !(cut.layers.is_empty() && layers.len() < 2 && nothing) {
        for layer in layers.iter().rev() {
            out.art(layer, Affine::IDENTITY);
        }
    }
    let head_long = out.write_patterns(head_long);
    let head_long = out.write_styles(head_long);
    let head_long = out.write_brushes(head_long);
    let head_long = out.write_arrows(drawing, head_long);
    out.symbols(drawing, head_long);
    out.out.extend_from_slice(&data[cut.tail]);
    if let Some(Some(texts)) = &out.texts {
        // (Those come after the others.)
        if let Some(Some(drawn)) = &out.drawn_texts {
            drawn.write(&mut out.out);
        }
        texts.write(&mut out.out);
    }
    if let (Some(page), false) = (out.page, out.first_texts.is_empty()) {
        // (Where they are in a document that has some.)
        let mut all = String::new();
        write::texts(&mut all, &out.first_texts, [page.x, page.y]);
        let ends = parts::find(&out.out, 0, b"%%EndSetup");
        match ends {
            Some(at) => _ = out.out.splice(at..at, all.into_bytes()),
            None => out.lose(LostKind::Text, None),
        }
    }
    out.looks.write(&mut out.out);
    let was = out.was.clone();
    let was = (&was.stage, &was.drawing);
    palette::write(
        &mut out.out,
        (stage, drawing),
        was,
        out.cmyk,
        &mut out.ramps,
    );
    out.ramps.write(&mut out.out);
    out.lost.sort_unstable();
    out.lost.dedup();
    Ok(SavedDrawing {
        data: out.out,
        lost: out.lost,
    })
}

// ---------------------------------------------------------------- what is so without being said

/// What a line can say for the objects after it, too.
const SLOTS: usize = 14;
const FILL: usize = 4;
const STROKE: usize = 5;
/// The first of the five of a stroke: cap, join, width, miter limit, dashes.
const STYLE: usize = 8;
/// What each says where nothing was said, in an RGB drawing.
const USUAL: [&str; SLOTS] = [
    "0 A",
    "0 Xw",
    "0 O",
    "0 R",
    "0 0 0 0 0 0 0 Xa",
    "0 0 0 0 0 0 0 XA",
    "0 XR",
    "0 1 0 0 0 Xy",
    "0 J",
    "0 j",
    "1 w",
    "10 M",
    "[]0 d",
    "0 D",
];

/// What holds for a fill or a stroke after a gradient: that gradient, until a color is said again.
/// (Illustrator 30.4 fills what comes next with it.)
const LAID: &str = "Bb";

/// What holds is not known: whatever is wanted has to be said. (Illustrator goes on in a layer with
/// what held at the end of the one before.)
const UNKNOWN: &str = "?";

/// The lines that hold now. `None`: as at the beginning of a layer.
#[derive(Clone, Debug, Default, PartialEq)]
struct Lines([Option<Arc<str>>; SLOTS]);

/// What holds where nothing was said.
fn usual(slot: usize, cmyk: bool) -> &'static str {
    match slot {
        FILL if cmyk => "0 0 0 1 k",
        STROKE if cmyk => "0 0 0 1 K",
        _ => USUAL[slot],
    }
}

fn slot(operator: &str) -> Option<usize> {
    Some(match operator {
        "A" => 0,
        "Xw" => 1,
        "O" => 2,
        "R" => 3,
        "g" | "k" | "Xa" | "x" | "Xk" | "Xx" | "Xs" | "p" => FILL,
        "G" | "K" | "XA" | "X" | "XK" | "XX" | "XS" | "P" => STROKE,
        "XR" => 6,
        "Xy" => 7,
        "D" => 13,
        _ => return None,
    })
}

impl Lines {
    fn unknown() -> Self {
        Lines(std::array::from_fn(|_| Some(UNKNOWN.into())))
    }

    /// Follows a line, if it is not in a comment. Whether it says something of this kind.
    fn line(&mut self, line: &str) -> bool {
        if line.starts_with("%_") {
            return false;
        }
        let operator = line.rsplit_once(' ').map_or(line, |(_, op)| op);
        if let Some(slot) = slot(operator) {
            self.0[slot] = Some(line.into());
            return true;
        }
        if operator == LAID {
            let slot = if line.starts_with('1') { STROKE } else { FILL };
            self.0[slot] = Some(LAID.into());
            return false;
        }
        if !matches!(operator, "J" | "j" | "w" | "M" | "d") {
            return false;
        }
        // `0 J 0 j 1 w 10 M [6 3 ]2 d`, or some of these.
        let mut from = 0;
        let mut in_list = false;
        for (at, c) in line.char_indices() {
            in_list = (in_list || c == '[') && c != ']';
            let one = line[from..=at].trim_start();
            let part = match c {
                _ if in_list || !one.ends_with(c) => continue,
                'J' => 0,
                'j' => 1,
                'w' => 2,
                'M' => 3,
                'd' => 4,
                _ => continue,
            };
            self.0[STYLE + part] = Some(one.into());
            from = at + 1;
        }
        true
    }

    fn get(&self, slot: usize, cmyk: bool) -> &str {
        self.0[slot].as_deref().unwrap_or(usual(slot, cmyk))
    }

    /// How a look says a fill or a stroke that is painted so.
    fn of_look(&self, stroke: bool, cmyk: bool, coat: &Coat) -> Vec<String> {
        let get = |slot: usize| match self.get(slot, cmyk) {
            UNKNOWN => usual(slot, cmyk).to_owned(),
            line => line.to_owned(),
        };
        let mut out = match stroke {
            true => vec![get(3)],
            false => vec![get(2)],
        };
        if coat.gradients.is_empty() {
            out.push(get(if stroke { STROKE } else { FILL }));
        }
        out.push("0 1 0 0 0 Xy".into());
        // (A fill has none: what holds for the next stroke says nothing of it.)
        let line = |slot: usize| match stroke {
            true => get(slot),
            false => usual(slot, cmyk).to_owned(),
        };
        let style = STYLE..STYLE + 5;
        out.push(style.map(line).collect::<Vec<_>>().join(" "));
        out.push(get(6));
        out.push(if stroke { "1 0 Xd" } else { "0 1 Xd" }.into());
        if !coat.gradients.is_empty() {
            let placed = |l: &&String| !l.ends_with(" Xm") && !l.ends_with(" Bm");
            out.extend(coat.gradients.iter().filter(placed).cloned());
            out.push(coat.gradients_end().into());
        }
        out
    }
}

// ---------------------------------------------------------------- the drawing as it was opened

/// An object of the file.
#[derive(Clone)]
struct Own<'p> {
    part: &'p Part,
    /// Where it is in `Was::stage`.
    path: PrimPath,
    before: Lines,
    after: Lines,
    /// All of it is in comments: it is in something with an effect.
    commented: bool,
    /// The thing itself, if it has a look: without that.
    itself: Option<Box<Own<'p>>>,
    /// It is that: how the whole is seen is not said with it.
    is_itself: bool,
}

struct Was<'p> {
    /// The file opened again.
    stage: Stage,
    drawing: PrimPath,
    fingerprint: String,
    cmyk: bool,
    /// By their numbers.
    objects: HashMap<usize, Own<'p>>,
}

impl<'p> Was<'p> {
    fn new(opened: OpenedDrawing, layers: &'p [Part], ranges: Ranges, data: &[u8]) -> Option<Self> {
        let (fingerprint, cmyk) = (opened.fingerprint.clone(), opened.cmyk);
        let mut stage = Stage::new();
        let author = AuthorId::new("user:file").ok()?;
        let pictures = (0..opened.pictures.len()).map(drawing::picture_path);
        let pictures: Vec<PrimPath> = pictures.collect();
        // (It is only looked at: as a preview nothing of it is written into a document, which takes
        // most of the time and as much memory again.)
        let made = stage.preview(&author, &|_| true, |tx| {
            // (An image is of footage: of each there is one, without a file.)
            for picture in &pictures {
                if let Some(folder) = picture.parent() {
                    ensure_folder(tx, &folder)?;
                }
                create(tx, picture, PrimType::ASSET, None)?;
            }
            opened.create(tx, None, None, &pictures)
        });
        let drawing = made.ok()?.0.path;
        let mut parts = HashMap::new();
        let mut state = Lines::default();
        for layer in layers {
            follow(layer, data, &mut state, false, &mut parts);
        }
        let mut objects = HashMap::new();
        let mut open = query::layers(&stage, &drawing);
        while let Some(path) = open.pop() {
            open.extend(query::artwork(&stage, &path));
            open.extend(query::mask(&stage, &path));
            let number = number_of(&stage, &path, &fingerprint);
            let own = |range: &Range<usize>, is_itself: bool| {
                let (part, before, after, commented) = parts.get(&(range.start, range.end))?;
                Some(Own {
                    part,
                    path: path.clone(),
                    before: before.clone(),
                    after: after.clone(),
                    commented: *commented,
                    itself: None,
                    is_itself,
                })
            };
            let known = number.and_then(|n| own(ranges.get(&n)?, false));
            if let Some((number, mut known)) = number.zip(known) {
                if let (PartKind::Styled, [made_of]) = (known.part.kind, known.part.own.as_slice())
                {
                    known.itself = own(&made_of.all, true).map(Box::new);
                }
                objects.insert(number, known);
            }
        }
        Some(Was {
            stage,
            drawing,
            fingerprint,
            cmyk,
            objects,
        })
    }
}

/// `ai:of`, if it is an object of this file.
fn number_of(stage: &Stage, art: &PrimPath, fingerprint: &str) -> Option<usize> {
    let view = stage.prim(art)?;
    let of = view.value("ai:of")?.as_str()?;
    let (file, number) = of.split_once(':')?;
    (file == fingerprint).then(|| number.parse().ok())?
}

type Found<'p> = HashMap<(usize, usize), (&'p Part, Lines, Lines, bool)>;

/// Every part by where it is in the data, with what holds before and after it, and whether it is in
/// comments.
fn follow<'p>(
    part: &'p Part,
    data: &[u8],
    state: &mut Lines,
    commented: bool,
    out: &mut Found<'p>,
) {
    if part.kind == PartKind::Layer {
        *state = Lines::default();
    }
    let before = state.clone();
    let inside = match part.parts.is_empty() {
        true => part.about.start,
        false => part.inside.start,
    };
    let say = |range: Range<usize>, state: &mut Lines| {
        let (text, _) = image::split(&data[range]);
        for line in text.split(['\r', '\n']) {
            let bare = line.strip_prefix("%_").filter(|_| commented);
            state.line(bare.unwrap_or(line));
        }
    };
    say(part.all.start..inside.max(part.all.start), state);
    let masks = part.mask.iter().flat_map(|m| &m.parts);
    let mut own = Lines::default();
    masks.for_each(|p| follow(p, data, &mut own, true, out));
    for inner in &part.parts {
        follow(inner, data, state, commented, out);
    }
    // (What it is made of is in comments after that: they say nothing about the next one.)
    let mut own = state.clone();
    let made_of = part.own.iter();
    made_of.for_each(|p| follow(p, data, &mut own, true, out));
    say(part.about.clone(), state);
    let key = (part.all.start, part.all.end);
    out.insert(key, (part, before, state.clone(), commented));
}

// ---------------------------------------------------------------- the same or not

/// For [`Save::is_same`]: what is done to all of an object, and not to what is in it.
const WHOLE: &[&str] = &[
    EFFECTS,
    "transform:opacity",
    "blend_mode",
    "isolated",
    "knockout",
];
const EFFECTS: &str = "its effects";

/// What an object says of the file it is from, and no more.
const NOT_SEEN: &[&str] = &["ai:of", "ai:source"];

/// Whether `a` and `b` have the same of their own: all but what is in them. `without`: these
/// attributes, or those that begin like them, do not count.
fn same_self(a: &PrimView<'_>, b: &PrimView<'_>, without: &[&str]) -> bool {
    let counts = |name: &&str| {
        let is = |w: &&str| *name == *w || w.ends_with(':') && name.starts_with(w);
        !NOT_SEEN.contains(name) && !without.iter().any(is)
    };
    let one_way = |a: &PrimView<'_>, b: &PrimView<'_>| {
        let mut names = a.attr_names().into_iter().filter(counts);
        // (What says that it is as usual says nothing: something was locked and is not any more.)
        names.all(|n| same_value(a.static_value(n), b.static_value(n)))
    };
    // A picture and a symbol are somewhere else than in the file read again: it says where that
    // was when it was opened.
    let source = a.value("source").and_then(Value::as_prim_ref);
    let known = a.value("ai:source").and_then(Value::as_str);
    let shows = source.is_none_or(|s| known == Some(&*s.to_string()));
    a.prim_type() == b.prim_type() && shows && one_way(a, b) && one_way(b, a)
}

/// (Where a pattern is in the project says nothing.)
fn same_value(a: Option<Value>, b: Option<Value>) -> bool {
    match (&a, &b) {
        (Some(Value::PrimRef(_)), Some(Value::PrimRef(_))) => true,
        _ => a == b,
    }
}

/// Whether they do the same to what is in them, for all that is written.
fn close(a: Affine, b: Affine) -> bool {
    let all = a.as_coeffs().into_iter().zip(b.as_coeffs());
    all.into_iter().all(|(a, b)| (a - b).abs() < 1e-7)
}

// ---------------------------------------------------------------- writing

struct Save<'s, 'p> {
    stage: &'s Stage,
    sources: &'s dyn Sources,
    cmyk: bool,
    data: &'p [u8],
    /// (Counted: what is looked up in it stays while lines are written.)
    was: Rc<Was<'p>>,
    out: Vec<u8>,
    now: Lines,
    names: Ids,
    lost: Vec<Lost>,
    /// Where the page begins on the canvas.
    ruler: Option<Vec2>,
    /// The texts, once one is moved or says something else. `None` in it: there are none, or they
    /// are not read.
    texts: Option<Option<Engine>>,
    /// Those that looks and effects have drawn, once one is moved.
    drawn_texts: Option<Option<Engine>>,
    /// The texts of a document that had none.
    first_texts: Vec<IllustratorText>,
    /// Where the text engine has the origin of the page.
    page: Option<Vec2>,
    ramps: Ramps,
    looks: Looks,
    brushes: Vec<brushes::Now>,
    /// The names of the arrowheads of the drawing.
    arrows: Vec<String>,
    patterns: Vec<patterns::Now>,
    styles: Vec<styles::Now>,
    painter: Painter<'s>,
    /// The next one is written as if nothing was done to the whole of it.
    bare: bool,
}

/// How a path is painted: what is said of that before it, and what after each of its outlines.
#[derive(Default)]
struct Coat {
    fill: bool,
    stroke: bool,
    /// Where its gradients lie.
    gradients: Vec<String>,
}

impl Coat {
    /// The line after what is painted with its gradients.
    fn gradients_end(&self) -> &'static str {
        match self.gradients.iter().any(|l| l == "1 Bb") {
            true => "2 BB",
            false => "0 BB",
        }
    }
}

/// How a path of the file was painted.
struct Kept<'w> {
    /// The lines that held for each of its fills and strokes.
    lines: Vec<(String, Lines)>,
    was: PrimView<'w>,
    there: Affine,
}

/// The pictures among what an object with effects draws, each with its opacity and blending.
#[derive(Default)]
struct Pictures {
    below: Vec<(ImageDraw, f64, usize)>,
    above: Vec<(ImageDraw, f64, usize)>,
    /// There is nothing else.
    alone: bool,
}

impl Pictures {
    /// `drawn`: the lowest first.
    fn of(drawn: &[DrawItem]) -> Self {
        let mut out = Pictures::default();
        let mut others = false;
        for item in drawn {
            let one = match item {
                DrawItem::Image(i) => Some((i.clone(), f64::from(i.opacity), 0)),
                DrawItem::Layer(l) => match l.items.as_slice() {
                    [DrawItem::Image(i)] if l.clip.is_none() && l.mask.is_none() => {
                        let blend = BLENDS.iter().position(|b| *b == l.blend).unwrap_or(0);
                        let opacity = f64::from(l.opacity * i.opacity);
                        Some((i.clone(), (opacity * 1e6).round() / 1e6, blend))
                    }
                    _ => None,
                },
                _ => None,
            };
            match one {
                Some(one) if others => out.above.push(one),
                Some(one) => out.below.push(one),
                None => others = true,
            }
        }
        out.alone = !others && !out.below.is_empty();
        out
    }
}

impl<'p> Save<'_, 'p> {
    fn line(&mut self, line: &str) {
        self.out.extend_from_slice(line.as_bytes());
        self.out.push(b'\r');
        if !line.starts_with('%') {
            self.now.line(line);
        }
    }

    /// Says what has to hold for what comes next, where something else does.
    fn hold(&mut self, want: &Lines, slots: &[usize]) {
        for slot in slots.iter().copied() {
            let line = want.get(slot, self.cmyk);
            if self.now.get(slot, self.cmyk) != line && line != LAID {
                let line = line.to_owned();
                self.line(&line);
            }
        }
    }

    fn copy(&mut self, range: Range<usize>) {
        self.out.extend_from_slice(&self.data[range]);
    }

    /// Lines of an object of the file, as if they were in no comment.
    fn lines(&self, own: &Own<'p>, range: Range<usize>) -> Cow<'p, [u8]> {
        match own.commented {
            true => Cow::Owned(uncommented(self.data, own.part, range)),
            false => Cow::Borrowed(&self.data[range]),
        }
    }

    fn lose(&mut self, what: LostKind, name: Option<&str>) {
        self.lost.push(Lost {
            what,
            object: name.map(str::to_owned),
        });
    }

    /// Whether all of it is as it was, and where it was; `within`: from where it is in to the
    /// drawing.
    fn is_as_it_was(&self, art: &PrimPath, own: &Own<'p>, within: Affine) -> bool {
        let parent = own.path.parent();
        let was = parent.map_or(Affine::IDENTITY, |p| place::in_drawing(&self.was.stage, &p));
        close(was, within) && self.same(art, &own.path)
    }

    fn same(&self, now: &PrimPath, was: &PrimPath) -> bool {
        self.is_same(now, was, &[])
    }

    /// `without`: these attributes of it do not count, but those of what is in it.
    fn is_same(&self, now: &PrimPath, was: &PrimPath, without: &[&str]) -> bool {
        let (Some(a), Some(b)) = (self.stage.prim(now), self.was.stage.prim(was)) else {
            return false;
        };
        let of = |stage: &Stage, art: &PrimPath| {
            let mut all = query::artwork(stage, art);
            all.extend(query::mask(stage, art));
            all
        };
        let (inside, before) = (of(self.stage, now), of(&self.was.stage, was));
        // (Another object with the same number would be another one's copy.)
        let number = |stage: &Stage, art: &PrimPath| {
            let view = stage.prim(art);
            let of = view.as_ref().and_then(|v| v.value("ai:of")?.as_str());
            of.map(str::to_owned)
        };
        same_self(&a, &b, without)
            && self.same_swatches(&a, &b)
            && self.same_brushes(&a, &b)
            && self.same_patterns(&a, &b)
            && self.same_style(&a, &b)
            && (without.contains(&EFFECTS) || self.same_effects(now, was))
            && inside.len() == before.len()
            && inside.iter().zip(&before).all(|(a, b)| {
                number(self.stage, a) == number(&self.was.stage, b) && self.same(a, b)
            })
    }

    fn same_effects(&self, now: &PrimPath, was: &PrimPath) -> bool {
        let all = (
            effects::of(self.stage, now),
            effects::of(&self.was.stage, was),
        );
        let same = |(now, was): (&PrimPath, &PrimPath)| {
            let views = self.stage.prim(now).zip(self.was.stage.prim(was));
            views.is_some_and(|(now, was)| same_self(&now, &was, &[]))
        };
        all.0.len() == all.1.len() && all.0.iter().zip(&all.1).all(same)
    }

    /// Whether the colors of the document that they are painted with are the same.
    fn same_swatches(&self, now: &PrimView<'_>, was: &PrimView<'_>) -> bool {
        let names = now.attr_names().into_iter();
        let mut items = names.filter_map(|n| n.strip_suffix(":swatch"));
        items.all(|item| {
            self.swatch(self.stage, now, item) == self.swatch(&self.was.stage, was, item)
        })
    }

    /// The color with a name that `item` is painted with.
    fn swatch(&self, stage: &Stage, view: &PrimView<'_>, item: &str) -> Option<palette::Said> {
        let of = |what: &str| view.value(&look::attr(item, what));
        let is = of("kind").and_then(Value::as_str) == Some("swatch");
        let swatch = of("swatch").filter(|_| is)?.as_prim_ref()?;
        let tint = of("tint").and_then(Value::as_f64).unwrap_or(100.0);
        palette::said(stage, swatch, tint, self.cmyk)
    }

    /// An object or a layer. `within`: from where it is in to the drawing.
    fn art(&mut self, art: &PrimPath, within: Affine) {
        let Some(view) = self.stage.prim(art) else {
            return;
        };
        let number = number_of(self.stage, art, &self.was.fingerprint);
        let own = number.and_then(|n| self.was.objects.get(&n)).cloned();
        if let Some(own) = &own
            && self.is_as_it_was(art, own, within)
        {
            if own.part.kind != PartKind::Layer {
                let all: Vec<usize> = (0..SLOTS).collect();
                self.hold(&own.before, &all);
            }
            let lines = self.lines(own, own.part.all.clone());
            self.out.extend_from_slice(&lines);
            self.now = own.after.clone();
            return;
        }
        let own = own.as_ref();
        let to = within * Placed::of(&view).matrix();
        if let Some(own) = own
            && self.moved(art, own, to)
        {
            return;
        }
        let is = |t: &PrimType| view.is_a(t);
        // The mask of anything but a group is one of a group around it.
        let is_group = is(&PrimType::ART_GROUP) || is(&PrimType::ART_LAYER);
        let mask = (!is_group).then(|| self.mask(art, to)).flatten();
        if mask.is_some() {
            self.line("0 Ae");
            self.line("u");
        }
        self.anew(art, &view, own, within);
        if mask.is_some() {
            self.line("U");
            self.about(None, mask);
            self.line("9 () XW");
        }
    }

    /// Writes what was changed. `within`: from where it is in to the drawing.
    fn anew(&mut self, art: &PrimPath, view: &PrimView<'_>, own: Option<&Own<'p>>, within: Affine) {
        let is = |t: &PrimType| view.is_a(t);
        let to = within * Placed::of(view).matrix();
        if is(&PrimType::ART_PATH) {
            return self.path(art, view, own, to);
        }
        if !effects::of(self.stage, art).is_empty() || !Item::all(view).is_empty() {
            if self.with_effects(art, view, own, within) {
                return;
            }
            self.lose(LostKind::Effect, name(view));
        }
        // (Its effects are gone: what it was made of is still there.)
        let itself = own.and_then(|own| own.itself.as_deref());
        let itself = itself.filter(|_| view.value("live:kind").is_none());
        self.itself(art, view, itself.or(own), to);
    }

    /// The same without its effects.
    fn itself(&mut self, art: &PrimPath, view: &PrimView<'_>, own: Option<&Own<'p>>, to: Affine) {
        let is = |t: &PrimType| view.is_a(t);
        // Only what is done to all of it is another.
        if let Some(own) = own.filter(|o| o.part.kind != PartKind::Layer)
            && (self.bare || own.is_itself)
            && (self.bare || is_plain(view))
            && (own.is_itself || self.was.stage.prim(&own.path).is_some_and(|v| is_plain(&v)))
            && self.unmoved_or_moved(art, own, to)
        {
            if !std::mem::take(&mut self.bare) {
                self.line("9 () XW");
            }
            return;
        }
        if is(&PrimType::ART_LAYER) {
            self.layer(art, view, own, to);
        } else if is(&PrimType::ART_GROUP) && view.value("live:kind").is_none() {
            self.group(art, view, own, to);
        } else if is(&PrimType::ART_TEXT) && self.text(art, view, own, to) {
            // (All of it is written.)
        } else if is(&PrimType::ART_INSTANCE) && self.instance(view, to) {
            // (What it shows is written with the symbol.)
        } else if is(&PrimType::ART_IMAGE) && self.image(view, own, to) {
            // (That is another one than was there, or none was.)
        } else {
            // What cannot be written anew stays as it was, if it was there.
            let what = match is(&PrimType::ART_TEXT) {
                true => LostKind::Text,
                false => LostKind::Placed,
            };
            self.lose(what, name(view));
            if let Some(own) = own {
                let all: Vec<usize> = (0..SLOTS).collect();
                self.hold(&own.before, &all);
                let lines = self.lines(own, own.part.all.clone());
                self.out.extend_from_slice(&lines);
                self.now = own.after.clone();
            }
        }
    }

    /// Writes a picture that is not from the file. `false`: it is, or there is none.
    fn image(&mut self, view: &PrimView<'_>, own: Option<&Own<'p>>, to: Affine) -> bool {
        let Some(source) = view.value("source").and_then(Value::as_prim_ref) else {
            return false;
        };
        let known = view.value("ai:source").and_then(Value::as_str);
        if own.is_some() && known == Some(source.as_str()) {
            return false;
        }
        let Some(picture) = self.sources.picture(self.stage, source) else {
            return false;
        };
        self.flags(view);
        let (opacity, blend) = match std::mem::take(&mut self.bare) {
            true => (1.0, 0),
            false => whole(view),
        };
        self.line(&format!("{blend} {} 0 0 0 Xy", number(opacity)));
        let name = name(view).unwrap_or("Image").to_owned();
        let lines = write::raster(&name, picture.size(), picture.pixels(), UP * to);
        self.out.extend(lines);
        self.dictionary(&name);
        true
    }

    /// Writes what is as it was, but maybe for its place and what is done to all of it. `false`: it
    /// is not, or that is not known.
    fn unmoved_or_moved(&mut self, art: &PrimPath, own: &Own<'p>, to: Affine) -> bool {
        let there = place::in_drawing(&self.was.stage, &own.path);
        if !close(there, to) || !self.is_same(art, &own.path, WHOLE) {
            return self.moved_but(art, own, to, WHOLE);
        }
        let all: Vec<usize> = (0..SLOTS).collect();
        self.hold(&own.before, &all);
        let lines = self.lines(own, own.part.all.clone());
        self.out.extend_from_slice(&lines);
        self.now = own.after.clone();
        true
    }

    /// Writes what is as it was but for its place. `false`: it is not, or that is not known.
    fn moved(&mut self, art: &PrimPath, own: &Own<'p>, to: Affine) -> bool {
        self.moved_but(art, own, to, &[])
    }

    /// `but`: these attributes do not count.
    fn moved_but(&mut self, art: &PrimPath, own: &Own<'p>, to: Affine, but: &[&str]) -> bool {
        const PLACE: &[&str] = &[
            "transform:position",
            "transform:anchor_point",
            "transform:scale",
            "transform:rotation",
            "transform:skew",
        ];
        let was = place::in_drawing(&self.was.stage, &own.path);
        let is_layer = own.part.kind == PartKind::Layer;
        // (The others are written anew when they are called something else.)
        let is_kept = !matches!(
            own.part.kind,
            PartKind::Path | PartKind::Compound | PartKind::Group | PartKind::Clip | PartKind::Text
        );
        let mut without = [PLACE, but].concat();
        if is_kept {
            without.extend(["name", "visible", "locked"]);
        }
        if is_layer || was.determinant().abs() < 1e-12 || !self.is_same(art, &own.path, &without) {
            return false;
        }
        let how = to * was.inverse();
        if !brushes::is_rigid(how) && brushes::has_brush(self.stage, art) {
            // (What a brush draws is as thick as before.)
            return false;
        }
        let by = Move::new(how, self.ruler);
        let lines = self.lines(own, own.part.all.clone());
        let Some((mut lines, texts)) = by.part(&lines, own.part) else {
            return false;
        };
        let mut before = own.before.clone();
        if is_kept && !self.said_anew(art, own, &mut before, &mut lines) {
            return false;
        }
        if !texts.is_empty() && !self.place_texts(&texts, how) {
            return false;
        }
        // (Its pattern can be one that was said before it.)
        for slot in [FILL, STROKE] {
            let line = before.0[slot].as_deref().and_then(|l| by.pattern(l));
            if let Some(line) = line {
                before.0[slot] = Some(line.into());
            }
        }
        let all: Vec<usize> = (0..SLOTS).collect();
        self.hold(&before, &all);
        self.say(&lines);
        true
    }

    /// Does `how` to texts of the file. `false`: they cannot be all, and none is.
    fn place_texts(&mut self, texts: &[TextAt], how: Affine) -> bool {
        let data = self.data;
        let engine = self.texts.get_or_insert_with(|| Engine::read(data));
        let Some(engine) = engine else { return false };
        if texts.iter().any(|t| t.drawn) {
            let drawn = &mut self.drawn_texts;
            drawn.get_or_insert_with(|| engine.read_drawn(data));
        }
        let mut drawn = self.drawn_texts.as_mut().and_then(Option::as_mut);
        let knows = |t: &TextAt| match t.drawn {
            true => drawn.as_ref().is_some_and(|e| e.knows(t.story)),
            false => engine.knows(t.story),
        };
        if !texts.iter().all(knows) {
            return false;
        }
        for text in texts {
            let engine = match (text.drawn, &mut drawn) {
                (true, Some(drawn)) => &mut **drawn,
                _ => &mut *engine,
            };
            let placed = engine.place(text.story, how);
            debug_assert!(placed.is_some(), "it knows them");
        }
        true
    }

    /// Has `lines`, an object of the file, say its name and whether it is locked and hidden, where
    /// that is another now; `before`: what holds before them. `false`: it is not known how.
    fn said_anew(
        &mut self,
        art: &PrimPath,
        own: &Own<'p>,
        before: &mut Lines,
        lines: &mut Vec<u8>,
    ) -> bool {
        let was = self.was.clone();
        let (Some(now), Some(then)) = (self.stage.prim(art), was.stage.prim(&own.path)) else {
            return false;
        };
        let flags = |view: &PrimView<'_>| {
            let hidden = !flag(view, "visible", true);
            [flag(view, "locked", false), hidden].map(u8::from)
        };
        let (new, old) = (flags(&now), flags(&then));
        if new != old {
            let ops = ["A", "Xw"];
            let say = |k: usize, v: u8| format!("{v} {}", ops[k]);
            (0..2).for_each(|k| before.0[k] = Some(say(k, new[k]).into()));
            *lines = with_flags(
                lines,
                own.part.kind,
                [say(0, new[0]), say(1, new[1])],
                |k| (new[k] != old[k]).then(|| say(k, old[k])),
            );
        }
        if name(&now) == name(&then) {
            return true;
        }
        let inner = own.part.own.first();
        let inner = inner.filter(|_| own.part.kind == PartKind::Styled);
        let called = inner.map_or(&own.part.about, |inner| &inner.about);
        let id = xml_id(&self.data[called.clone()]).map(|id| [b"/XMLUID : (", id, b") ;"].concat());
        let new = self.names.of(name(&now).unwrap_or_default());
        match id {
            Some(id) => {
                let last = lines.windows(id.len()).rposition(|w| w == id.as_slice());
                let Some(at) = last else { return false };
                let new = format!("/XMLUID : ({new}) ;");
                lines.splice(at..at + id.len(), new.into_bytes());
            }
            // Before the line that ends it, `9 () XW`.
            None => {
                let new =
                    format!("%_/ArtDictionary :\r%_/XMLUID : ({new}) ; (AI10_ArtUID) ,\r%_;\r%_\r");
                let end = lines.trim_ascii_end();
                let line = end.iter().rposition(|b| *b == b'\r').map_or(0, |at| at + 1);
                let at = if end.ends_with(b" XW") {
                    line
                } else {
                    lines.len()
                };
                lines.splice(at..at, new.into_bytes());
            }
        }
        true
    }

    /// Writes a text that says something else now, or that is new. `false`: it is not known how.
    fn text(
        &mut self,
        art: &PrimPath,
        view: &PrimView<'_>,
        own: Option<&Own<'p>>,
        to: Affine,
    ) -> bool {
        let source = |view: &PrimView<'_>| match view.value("text:source") {
            Some(Value::TextDocument(source)) => Some((**source).clone()),
            _ => None,
        };
        let Some(now) = source(view) else {
            return false;
        };
        let before = self.was.clone();
        let was = own.and_then(|o| Some((o, before.stage.prim(&o.path)?)));
        match was.filter(|(_, was)| was.is_a(&PrimType::ART_TEXT)) {
            Some((own, was)) => {
                let same = [
                    "text:kind",
                    "text:next",
                    "text:path_from",
                    "text:path_to",
                    "text:path_flipped",
                ];
                if same.iter().any(|attr| view.value(attr) != was.value(attr)) {
                    return false;
                }
                let Some(before) = source(&was) else {
                    return false;
                };
                self.changed_text(art, view, (own, &was, &before), &now, to)
            }
            None => self.new_text(art, view, now, to),
        }
    }

    fn changed_text(
        &mut self,
        art: &PrimPath,
        view: &PrimView<'_>,
        (own, was, before): (&Own<'p>, &PrimView<'_>, &TextDocument),
        now: &TextDocument,
        to: Affine,
    ) -> bool {
        // (Whether it is in a box at all, how far from its sides, and which way the lines go.)
        let kind = |d: &TextDocument| (d.box_size.is_some(), d.text_box, d.line_orientation);
        if kind(before) != kind(now) {
            return false;
        }
        let around = Around::of(self.stage, art, now);
        let around =
            around.filter(|a| Some(a) != Around::of(&self.was.stage, &own.path, before).as_ref());
        let there = place::in_drawing(&self.was.stage, &own.path);
        if there.determinant().abs() < 1e-12 {
            return false;
        }
        let how = to * there.inverse();
        let drawn = own.part.all.start..own.part.about.start;
        let drawn = self.lines(own, drawn);
        let Some((mut lines, texts)) = Move::new(how, self.ruler).lines(&drawn) else {
            return false;
        };
        let data = self.data;
        let engine = self.texts.get_or_insert_with(|| Engine::read(data));
        let (
            [
                TextAt {
                    story,
                    drawn: false,
                },
            ],
            Some(engine),
        ) = (texts.as_slice(), engine)
        else {
            return false;
        };
        let new = illustrator_text(now, Affine::IDENTITY);
        if before != now && engine.say(*story, before, &new, self.cmyk).is_none() {
            return false;
        }
        if !close(how, Affine::IDENTITY) && engine.place(*story, how).is_none() {
            return false;
        }
        if let Some(around) = &around {
            let (curves, closed) = around.curves(to);
            if curves.is_empty() || engine.shape(*story, &curves, closed).is_none() {
                return false;
            }
            // It is in the object, too: `X= … X+`.
            let from = parts::find(&lines, 0, b"\rX=\r").map(|at| at + 4);
            let upto = from.and_then(|from| parts::find(&lines, from - 1, b"\rX+\r"));
            if let Some((from, upto)) = from.zip(upto) {
                let new = self.around(around, to);
                lines.splice(from..upto + 1, new);
            }
        }
        let mut want = own.before.clone();
        want.line(&format!("{} A", u8::from(flag(view, "locked", false))));
        want.line(&format!("{} Xw", u8::from(!flag(view, "visible", true))));
        self.hold(&want, &(0..SLOTS).collect::<Vec<_>>());
        let own_flags = |l: &&[u8]| l.ends_with(b" A") || l.ends_with(b" Xw");
        let ended = lines.split_inclusive(|b| *b == b'\r');
        let lines: Vec<u8> = ended
            .filter(|l| !own_flags(&l.trim_ascii_end()))
            .flatten()
            .copied()
            .collect();
        self.say(&lines);
        let bare = std::mem::take(&mut self.bare);
        if bare == own.is_itself && (bare || whole(view) == whole(was)) {
            self.about_again(own, name(was), name(view), &[]);
        } else {
            self.bare = bare;
            self.about_text(view, now);
        }
        true
    }

    fn new_text(
        &mut self,
        art: &PrimPath,
        view: &PrimView<'_>,
        now: TextDocument,
        to: Affine,
    ) -> bool {
        let Some(page) = self.page else {
            return false;
        };
        let to_canvas = Affine::translate(page) * to;
        let mut new = illustrator_text(&now, to_canvas);
        let as_numbers = |c: &[Point; 4]| {
            let [a, b, c, d] = c;
            [a.x, a.y, b.x, b.y, c.x, c.y, d.x, d.y]
        };
        if view.value("text:kind").and_then(Value::as_str) == Some("path") {
            let Some(around) = Around::of(self.stage, art, &now) else {
                return false;
            };
            let (curves, closed) = around.curves(to_canvas);
            if curves.is_empty() {
                return false;
            }
            // (The path is on the canvas itself.)
            new = illustrator_text(&now, Affine::IDENTITY);
            let number = |attr: &str| view.value(attr).and_then(Value::as_f64).unwrap_or(0.0);
            let flipped = flag(view, "text:path_flipped", false);
            let margins = [number("text:path_from"), number("text:path_to")];
            // (Margins are as long as the text's own coordinates say.)
            let larger = to_canvas.determinant().abs().sqrt();
            new.on_path = Some(TextOnPath {
                range: range_of(&curves, closed, margins.map(|v| v * larger), flipped),
                curves: curves.iter().map(as_numbers).collect(),
                flipped,
            });
        } else if let Some(shape) = Around::line(self.stage, art) {
            let (curves, _) = shape.curves(Affine::IDENTITY);
            new.shape = curves.iter().map(as_numbers).collect();
        }
        let data = self.data;
        let engine = self.texts.get_or_insert_with(|| Engine::read(data));
        let story = match engine {
            Some(engine) => engine.add(&new, self.cmyk),
            None => {
                self.first_texts.push(new);
                Some(self.first_texts.len() - 1)
            }
        };
        let Some(story) = story else {
            return false;
        };
        self.flags(view);
        for line in ["/AI11Text :", "0 /FreeUndo ,", "0 /FrameIndex ,"] {
            self.line(line);
        }
        self.line(&format!("{story} /StoryIndex ,"));
        for line in ["2 /TextAntialiasing ,", ";", ""] {
            self.line(line);
        }
        self.about_text(view, &now);
        true
    }

    /// The lines of what a text is in or runs along: a path that is not painted.
    fn around(&mut self, around: &Around, to: Affine) -> Vec<u8> {
        let before = std::mem::take(&mut self.out);
        for contour in &around.contours {
            self.line(&format!("{} As", contour.anchors.len()));
            self.contour(contour, to * around.to);
            self.line(if contour.closed { "n" } else { "N" });
        }
        std::mem::replace(&mut self.out, before)
    }

    /// The name of a text, which is its first words if it has none, and how it is seen.
    fn about_text(&mut self, view: &PrimView<'_>, text: &TextDocument) {
        let words = text.text.split(['\r', '\n']).next().unwrap_or_default();
        let words = words.trim();
        let named = name(view).or(Some(words).filter(|w| !w.is_empty()));
        if let Some(named) = named {
            let named = named.to_owned();
            self.dictionary(&named);
        }
        if !std::mem::take(&mut self.bare) {
            self.seen(view, "6 () XW");
        }
    }

    fn inside(&mut self, art: &PrimPath, to: Affine) {
        for inner in query::artwork(self.stage, art).iter().rev() {
            self.art(inner, to);
        }
    }

    fn layer(&mut self, art: &PrimPath, view: &PrimView<'_>, own: Option<&Own<'p>>, to: Affine) {
        let before = self.was.clone();
        let was = own.and_then(|o| Some((o, before.stage.prim(&o.path)?)));
        let begins = was
            .as_ref()
            .filter(|(_, was)| same_self(view, was, &["transform:", "look", "fill", "stroke"]))
            .map(|(own, _)| own.part.all.start..own.part.inside.start);
        self.now = Lines::unknown();
        match begins {
            Some(range) => {
                self.copy(range.clone());
                self.follow(range);
            }
            None => {
                let on = |attr: &str, or: bool| u8::from(flag(view, attr, or));
                let color = view.value("color").and_then(Value::as_f64).unwrap_or(0.0) as i64;
                let [r, g, b] = write::LAYER_COLORS[color.rem_euclid(7) as usize];
                let dim = view.value("dim").and_then(Value::as_f64);
                self.line("%AI5_BeginLayer");
                self.line(&format!(
                    "{} {} {} {} {} 0 {} {color} {r} {g} {b} 0 {} 0 Lb",
                    on("visible", true),
                    1 - on("outline", false),
                    1 - on("locked", false),
                    on("print", true),
                    u8::from(dim.is_some()),
                    on("visible", true),
                    number(dim.unwrap_or(50.0)),
                ));
                let name = name(view).unwrap_or("Layer").to_owned();
                self.line(&format!("({}) Ln", string(&name)));
                self.line("0 AE");
                self.dictionary(&name);
                self.line(&format!("{} A", on("locked", false)));
                self.line(&format!("{} Xw", 1 - on("visible", true)));
                if query::mask(self.stage, art).is_some() {
                    self.lose(LostKind::Mask, Some(&name));
                }
            }
        }
        self.inside(art, to);
        let ends = was.filter(|(_, was)| whole(view) == whole(was));
        if let Some((own, _)) = ends {
            return self.copy(own.part.about.clone());
        }
        if whole(view) != (1.0, 0) {
            self.seen(view, "7 () XW");
        }
        self.line("LB");
        self.line("%AI5_EndLayer--");
    }

    /// Follows what was copied from the data.
    fn follow(&mut self, range: Range<usize>) {
        let (text, _) = image::split(&self.data[range]);
        for line in text.split(['\r', '\n']) {
            self.now.line(line);
        }
    }

    /// Writes lines as those of the data are.
    fn say(&mut self, lines: &[u8]) {
        self.out.extend_from_slice(lines);
        let (text, _) = image::split(lines);
        for line in text.split(['\r', '\n']) {
            self.now.line(line);
        }
    }

    fn group(&mut self, art: &PrimPath, view: &PrimView<'_>, own: Option<&Own<'p>>, to: Affine) {
        let bare = std::mem::take(&mut self.bare);
        // One that was ungrouped is nothing itself.
        if flag(view, "dissolved", false) {
            return self.inside(art, to);
        }
        let inside = query::artwork(self.stage, art);
        if inside.is_empty() {
            return;
        }
        if !bare && !Item::all(view).is_empty() {
            self.lose(LostKind::Look, name(view));
        }
        self.flags(view);
        let clips = |o: &PrimPath| {
            let view = self.stage.prim(o);
            view.is_some_and(|v| flag(&v, "clips", false))
        };
        let clip = inside.iter().any(clips);
        self.line(if clip { "q" } else { "u" });
        // (The clipping path is the topmost, and the last in the data.)
        self.inside(art, to);
        self.line(if clip { "Q" } else { "U" });
        let before = self.was.clone();
        let was = own.and_then(|o| Some((o, before.stage.prim(&o.path)?)));
        let about = was.filter(|(own, was)| {
            let kind = [PartKind::Group, PartKind::Clip].contains(&own.part.kind);
            let without = ["transform:position", "transform:anchor", "transform:scale"];
            let more = ["transform:rotation", "transform:skew", "visible", "locked"];
            let whole: &[&str] = if bare { WHOLE } else { &[] };
            let without = [&["name"], &without[..], &more[..], whole].concat();
            let moved = !close(to, place::in_drawing(&before.stage, &own.path));
            let same = bare == own.is_itself && same_self(view, was, &without);
            kind && same && (own.part.mask.is_none() || !moved)
        });
        match about {
            Some((own, was)) => self.about_again(own, name(&was), name(view), &[]),
            None => {
                let mask = self.mask(art, to);
                self.about(name(view), mask);
                if !bare {
                    self.seen(view, "6 () XW");
                }
            }
        }
    }

    /// How a group or a layer is seen as a whole.
    fn seen(&mut self, view: &PrimView<'_>, end: &str) {
        if is_plain(view) {
            return self.line("9 () XW");
        }
        let (opacity, blend) = whole(view);
        self.line(&format!("{blend} {} {} 0 Xy", number(opacity), apart(view)));
        self.line("0 0 Xd");
        self.line(end);
    }

    fn dictionary(&mut self, name: &str) {
        self.about(Some(name), None);
    }

    /// The name of what has just ended, and the lines of its opacity mask ([`Save::mask`]).
    fn about(&mut self, name: Option<&str>, mask: Option<Vec<u8>>) {
        if name.is_none() && mask.is_none() {
            return;
        }
        self.line("%_/ArtDictionary :");
        if let Some(name) = name {
            let id = self.names.of(name);
            self.line(&format!("%_/XMLUID : ({id}) ; (AI10_ArtUID) ,"));
        }
        self.out.extend(mask.into_iter().flatten());
        self.line("%_;");
        self.line("%_");
    }

    /// What the dictionary of `art` says of its opacity mask, all of it in comments. `to`: from
    /// `art` to the drawing.
    fn mask(&mut self, art: &PrimPath, to: Affine) -> Option<Vec<u8>> {
        let mask = query::mask(self.stage, art)?;
        let view = self.stage.prim(&mask)?;
        let on = |attr: &str, or: bool| u8::from(flag(&view, attr, or));
        // (What holds around it says nothing about what is in it.)
        let (before, now) = (std::mem::take(&mut self.out), std::mem::take(&mut self.now));
        self.line("u");
        self.inside(&mask, to * Placed::of(&view).matrix());
        self.line("U");
        self.line("9 () XW");
        let inside = std::mem::replace(&mut self.out, before);
        self.now = now;
        let head = format!(
            "%_/Mask :\r%_{} /Bool (Clipping) ,\r%_{} /Bool (Inverted) ,\r%_{} /Bool (Disabled) ,\r%_X=\r",
            on("clip", true),
            on("inverted", false),
            1 - on("enabled", true),
        );
        let mut out = head.into_bytes();
        out.extend(commented(&inside));
        let tail = format!(
            "%_X+\r%_ (Art) ,\r%_{} /Bool (Linked) ,\r%_; (AI9_Mask) ,\r",
            on("linked", true)
        );
        out.extend(tail.into_bytes());
        Some(out)
    }

    /// Whether it is locked, and hidden.
    fn flags(&mut self, view: &PrimView<'_>) {
        let mut want = Lines::default();
        want.line(&format!("{} A", u8::from(flag(view, "locked", false))));
        want.line(&format!("{} Xw", u8::from(!flag(view, "visible", true))));
        self.hold(&want, &[0, 1]);
    }

    fn path(&mut self, art: &PrimPath, view: &PrimView<'_>, own: Option<&Own<'p>>, to: Affine) {
        let mut done = Vec::new();
        for effect in effects::of(self.stage, art) {
            if effects::item(self.stage, &effect).is_some() {
                continue;
            }
            let off = self.stage.prim(&effect);
            let off = off.and_then(|v| v.static_value("enabled")) == Some(Value::Bool(false));
            match Set::read_any(self.stage, &effect).filter(appearance::is_said) {
                Some(set) => done.push((set, off)),
                None => self.lose(LostKind::Effect, name(view)),
            }
        }
        let Some(outline) = shape::outline(view).filter(|o| !o.is_empty()) else {
            return;
        };
        let contours: Vec<&Contour> = outline
            .contours
            .iter()
            .filter(|c| !c.anchors.is_empty())
            .collect();
        let (guide, clips) = (flag(view, "guide", false), flag(view, "clips", false));
        self.flags(view);
        let before = self.was.clone();
        let was = own.and_then(|o| Some((o, before.stage.prim(&o.path)?)));
        let was = was.filter(|(own, _)| {
            let kinds = [PartKind::Path, PartKind::Compound];
            kinds.contains(&own.part.kind)
        });
        // Only what is about it is another: its name, whether it is locked.
        let same_look = was.as_ref().filter(|(own, was)| {
            let there = close(to, place::in_drawing(&before.stage, &own.path));
            there
                && same_self(view, was, &["name", "visible", "locked"])
                && self.same_swatches(view, was)
                && self.same_brushes(view, was)
                && self.same_patterns(view, was)
                && self.same_style(view, was)
                && self.same_effects(art, &own.path)
        });
        if let Some((own, _)) = same_look {
            let drawn = own.part.all.start..own.part.about.start;
            self.hold(&own.before, &(2..SLOTS).collect::<Vec<_>>());
            let text = self.lines(own, drawn);
            let text = String::from_utf8_lossy(&text);
            let own_flags = |l: &&str| l.ends_with(" A") || l.ends_with(" Xw");
            let lines = text.split_terminator('\r').filter(|l| !own_flags(l));
            lines.for_each(|l| self.line(l));
            return self.about_path(view, was, true);
        }
        let drawn = to * place::bez_path(&outline);
        let kept = own.and_then(|own| self.kept(own, before.stage.prim(&own.path)?));
        let items = self.items_of(view);
        // (An effect of one of them that nobody knows, or that is of none.)
        let on = effects::of(self.stage, art).into_iter();
        let on = on
            .filter(|e| effects::item(self.stage, e).is_some())
            .count();
        if items.iter().map(|i| i.effects.len()).sum::<usize>() < on {
            self.lose(LostKind::Effect, name(view));
        }
        // (A graphic style is said of an object with a look of its own.)
        let styled = view.value("style").is_some();
        let plain = match guide || clips {
            // (How it is painted is said, although it is not seen.)
            true => Some((
                [false, true].map(|stroke| items.iter().find(|i| i.stroke == stroke)),
                whole(view),
            )),
            false if !done.is_empty() || styled => None,
            false => Item::plain(&items, whole(view)),
        };
        let Some((found, whole)) = plain else {
            let about = (view, art, done.as_slice());
            return self.styled(about, own, kept.as_ref(), &items, &contours, &drawn, to);
        };
        let (mut coat, want) = self.paint(view, kept.as_ref(), found, whole, &drawn, to);
        if guide || clips {
            coat.gradients.clear();
        }
        self.hold(&want, &(2..SLOTS).collect::<Vec<_>>());
        self.outlines(&contours, to, &coat, guide, clips);
        self.about_path(view, was, false);
    }

    /// The fills and strokes of `view`, with the brushes of these.
    fn items_of(&self, view: &PrimView<'_>) -> Vec<Item> {
        let mut items = Item::all(view);
        let on = effects::of(self.stage, view.path()).into_iter();
        let on = on.filter_map(|effect| {
            let set = Set::read_any(self.stage, &effect).filter(appearance::is_said)?;
            let off = !flag(&self.stage.prim(&effect)?, "enabled", true);
            Some((effects::item(self.stage, &effect)?, (set, off)))
        });
        let on: Vec<(String, (Set, bool))> = on.collect();
        for item in &mut items {
            let own = on.iter().filter(|(of, _)| *of == item.name);
            item.effects = own.map(|(_, effect)| effect.clone()).collect();
            let brush = view.value(&look::attr(&item.name, "brush"));
            let brush = brush.and_then(Value::as_prim_ref).filter(|_| item.stroke);
            item.brush = brush.and_then(|path| self.brush(path)).cloned();
            item.arrows = ["arrow_start", "arrow_end"].map(|which| {
                let name = view.value(&look::attr(&item.name, which));
                let name = name.and_then(Value::as_str).filter(|_| item.stroke)?;
                let known = self.arrows.iter().any(|arrow| arrow == name);
                known.then(|| name.to_owned())
            });
        }
        items
    }

    /// Draws them, painted as `coat` says and the lines before it.
    fn outlines(
        &mut self,
        contours: &[&Contour],
        to: Affine,
        coat: &Coat,
        guide: bool,
        clips: bool,
    ) {
        let compound = contours.len() > 1;
        if compound {
            self.line("*u");
        }
        for contour in contours {
            self.line(&format!("{} As", contour.anchors.len()));
            self.contour(contour, to);
            coat.gradients.iter().for_each(|l| self.line(l));
            let paint = match (clips, coat.fill, coat.stroke) {
                (true, ..) | (_, false, false) => "n",
                (_, true, true) => "b",
                (_, true, false) => "f",
                (_, false, true) => "s",
            };
            if clips {
                self.line("h");
                self.line("W");
            }
            // (A guide says how it is painted when it is none any more.)
            match (guide, contour.closed) {
                (true, true) => self.line("(n) *"),
                (true, false) => self.line("(N) *"),
                (false, true) => self.line(paint),
                (false, false) => self.line(&paint.to_uppercase()),
            }
            if !coat.gradients.is_empty() {
                self.line(coat.gradients_end());
            }
        }
        if compound {
            self.line("*U");
        }
    }

    /// A path of several fills and strokes: what these draw, the path itself, which is not painted,
    /// in comments, and the name of its look.
    #[allow(clippy::too_many_arguments)]
    fn styled(
        &mut self,
        (view, art, effects): (&PrimView<'_>, &PrimPath, &[(Set, bool)]),
        own: Option<&Own<'p>>,
        kept: Option<&Kept<'_>>,
        items: &[Item],
        contours: &[&Contour],
        outline: &BezPath,
        to: Affine,
    ) {
        let slots: Vec<usize> = (2..SLOTS).collect();
        self.line("0 Ae");
        self.line("u");
        let mut lines = Vec::with_capacity(items.len());
        // What it draws goes by its effects; copies are below it.
        let seen: Vec<Set> = effects
            .iter()
            .filter(|(_, off)| !off)
            .map(|(set, _)| set.clone())
            .collect();
        let mut shown = Vec::new();
        if !seen.is_empty() {
            let all =
                bae_draw::effects::shown(outline, &seen, bae_draw::scene::around(view)).into_iter();
            shown.extend(all.map(|(path, by)| (Some(drawing::outline_of(&path)), path, by)));
        }
        if shown.is_empty() {
            shown.push((None, outline.clone(), Affine::IDENTITY));
        }
        // Shadows and glows are pictures; of what is blurred all of it is one.
        let mut pictures = Pictures::default();
        if seen.iter().any(bae_draw::effects::is_soft) {
            pictures = Pictures::of(&self.undimmed(art));
            if pictures.below.is_empty() && pictures.above.is_empty() {
                self.lose(LostKind::Effect, name(view));
            }
        }
        // What a scribble or the Pathfinder makes of it is written as it is drawn.
        // (And what is done to one of its fills or strokes before something is done to all.)
        let has_own = |i: &Item| i.visible && i.effects.iter().any(|(_, off)| !off);
        let is_first = |e: &Set| bae_draw::effects::is_first(e.name);
        let made = seen.iter().any(bae_draw::effects::is_made)
            || items.iter().any(has_own) && !seen.iter().all(is_first);
        if made {
            let drawn = self.undimmed(art);
            if !self.items(&drawn) {
                self.lose(LostKind::Effect, name(view));
            }
            pictures = Pictures::default();
        }
        pictures.below.iter().for_each(|p| self.effect_picture(p));
        let last = shown.len() - 1;
        for (n, (changed, outline, by)) in shown.iter().enumerate() {
            let larger = by.determinant().abs().sqrt();
            let own: Vec<&Contour> = changed.iter().flat_map(|o| &o.contours).collect();
            let (contours, at) = match changed {
                Some(_) => (own.as_slice(), Affine::IDENTITY),
                None => (contours, to),
            };
            for item in items.iter().rev() {
                let found = [false, true].map(|stroke| Some(item).filter(|i| i.stroke == stroke));
                let how = (item.opacity, item.blend);
                let (coat, mut want) = self.paint(view, kept, found, how, outline, *by * to);
                if n == last {
                    lines.push((item, want.of_look(item.stroke, self.cmyk, &coat)));
                }
                if !item.visible || pictures.alone || made {
                    continue;
                }
                // What is done to it alone.
                let own: Vec<Set> = item
                    .effects
                    .iter()
                    .filter(|(_, off)| !off)
                    .map(|(set, _)| set.clone())
                    .collect();
                let around = bae_draw::scene::around_item(view, &item.name);
                let (own_outline, count) =
                    bae_draw::effects::outlined(outline.clone(), &own, around);
                let changed = (count > 0).then(|| drawing::outline_of(&own_outline));
                let own_contours: Vec<&Contour> =
                    changed.iter().flat_map(|o| &o.contours).collect();
                let (outline, contours, at) = match count {
                    0 => (outline, contours, at),
                    _ => (&own_outline, own_contours.as_slice(), Affine::IDENTITY),
                };
                let more = match count < own.len() {
                    true => Some(self.item_drawn(art, &item.name)),
                    false => self.more_than_a_line(view, item, outline),
                };
                if let Some(all) = more {
                    // (What it covers, as one.)
                    self.line("0 Ae");
                    self.line("u");
                    if !self.items(&all) {
                        self.lose(LostKind::Stroke, name(view));
                    }
                    self.line("U");
                    if how == (1.0, 0) {
                        self.line("9 () XW");
                        continue;
                    }
                    let (opacity, blend) = how;
                    self.line(&format!("{blend} {} 0 2 0 Xy", number(opacity)));
                    self.line("0 0 Xd");
                    self.line("6 () XW");
                    continue;
                }
                let mut wide = stroke_style(view, &item.name).width * larger;
                if item.stroke && (larger - 1.0).abs() > 1e-9 {
                    want.line(&format!("{} w", number(wide)));
                }
                let Some(inside) = item.side else {
                    self.hold(&want, &slots);
                    self.outlines(contours, at, &coat, false, false);
                    continue;
                };
                // Twice as wide, and cut along the outline, or all around it.
                wide *= 2.0;
                let mut twice = want.clone();
                twice.line(&format!("{} w", number(wide)));
                self.line("0 Ae");
                self.line("q");
                self.hold(&twice, &slots);
                self.outlines(contours, at, &coat, false, false);
                let far = outline.bounding_box().inflate(wide + 10.0, wide + 10.0);
                let corners = [
                    [far.x0, far.y0],
                    [far.x1, far.y0],
                    [far.x1, far.y1],
                    [far.x0, far.y1],
                ];
                let around = Contour {
                    closed: true,
                    anchors: corners.map(Anchor::corner).to_vec(),
                };
                let mut rule = self.now.clone();
                rule.line(if inside { "0 XR" } else { "1 XR" });
                self.hold(&rule, &slots);
                let compound = !inside || contours.len() > 1;
                if compound {
                    self.line("*u");
                }
                for contour in contours {
                    self.clip(contour, at);
                }
                if !inside {
                    self.clip(&around, Affine::IDENTITY);
                }
                if compound {
                    self.line("*U");
                }
                self.line("Q");
                self.line("9 () XW");
            }
        }
        pictures.above.iter().for_each(|p| self.effect_picture(p));
        self.line("U");
        self.seen(view, "6 () XW");
        // The path itself.
        let before = std::mem::take(&mut self.out);
        self.outlines(contours, to, &Coat::default(), false, false);
        if let Some(name) = name(view) {
            let name = name.to_owned();
            self.dictionary(&name);
        }
        let itself = std::mem::replace(&mut self.out, before);
        self.out.extend(commented(&itself));
        // The look it had, or a new one.
        let was = kept.filter(|kept| {
            let of_look = |attr: &&str| {
                let own = ["fill", "stroke"].iter().any(|item| attr.starts_with(item));
                own || ["look", "transform:opacity", "blend_mode"].contains(attr)
            };
            let same =
                |attr: &str| same_value(view.static_value(attr), kept.was.static_value(attr));
            let mut names = view.attr_names();
            names.extend(kept.was.attr_names());
            let own = own.is_some_and(|own| self.same_effects(art, &own.path));
            names.into_iter().filter(of_look).all(same)
                && self.same_swatches(view, &kept.was)
                && self.same_brushes(view, &kept.was)
                && self.same_patterns(view, &kept.was)
                && self.same_style(view, &kept.was)
                && own
        });
        let own = own.filter(|own| own.part.kind == PartKind::Styled && was.is_some());
        let called = own.and_then(|own| {
            let about = self.lines(own, own.part.about.clone());
            let last = about.trim_ascii_end();
            let from = last.iter().rposition(|b| matches!(b, b'\r' | b'\n'));
            Some(last[from.map_or(0, |at| at + 1)..].to_vec()).filter(|l| l.ends_with(b" XW"))
        });
        match called {
            Some(line) => {
                self.out.extend_from_slice(&line);
                self.out.push(b'\r');
            }
            None => {
                lines.reverse();
                let look =
                    appearance::look_of(&lines, effects, whole(view), "0 0", self.cmyk, None);
                let name = match self.style_name(view, &look) {
                    Some(style) => style,
                    None => self.looks.name(look),
                };
                self.line(&format!("1 ({}) XW", string(&name)));
            }
        }
    }

    /// All that `art` draws, but not seen through: the lowest first.
    fn undimmed(&self, art: &PrimPath) -> Vec<DrawItem> {
        let Some(drawing) = query::drawing_of(self.stage, art) else {
            return Vec::new();
        };
        let within = art.parent().map(|p| place::in_drawing(self.stage, &p));
        let painter = Painter::new(self.stage, &drawing, self.sources);
        painter.undimmed(art, within.unwrap_or(Affine::IDENTITY))
    }

    /// The fill or stroke `item` of `art` as it is drawn with what is done to it alone.
    fn item_drawn(&self, art: &PrimPath, item: &str) -> Vec<DrawItem> {
        let Some(drawing) = query::drawing_of(self.stage, art) else {
            return Vec::new();
        };
        let within = art.parent().map(|p| place::in_drawing(self.stage, &p));
        let painter = Painter::new(self.stage, &drawing, self.sources);
        painter.item(art, item, within.unwrap_or(Affine::IDENTITY))
    }

    /// Something that is no path, with its effects: what these draw, the thing itself in comments,
    /// and the name of its look. `within`: from where it is in to the drawing. `false`: that cannot
    /// be written, and nothing was.
    fn with_effects(
        &mut self,
        art: &PrimPath,
        view: &PrimView<'_>,
        own: Option<&Own<'p>>,
        within: Affine,
    ) -> bool {
        let all = effects::of(self.stage, art).into_iter();
        let all = all.filter(|e| effects::item(self.stage, e).is_none());
        let all = all.map(|effect| {
            let set = Set::read_any(self.stage, &effect).filter(appearance::is_said)?;
            Some((set, !flag(&self.stage.prim(&effect)?, "enabled", true)))
        });
        let Some(all) = all.collect::<Option<Vec<(Set, bool)>>>() else {
            return false;
        };
        // (Where Illustrator has the mask of such a group is not known.)
        let is_layer = view.is_a(&PrimType::ART_LAYER);
        if is_layer || query::mask(self.stage, art).is_some() {
            return false;
        }
        // Fills and strokes beside those of what is in it.
        let items = self.items_of(view);
        let to = within * Placed::of(view).matrix();
        let itself = own.map(|own| match view.value("live:kind") {
            None => own.itself.as_deref().unwrap_or(own),
            // (Something else is done to it, too.)
            Some(_) => own,
        });
        let on = || all.iter().filter(|(_, off)| !off).map(|(set, _)| set);
        let active = on().next().is_some() || !items.is_empty();
        // Letters are drawn as outlines: a second text would be one in another place, too.
        let as_items =
            has_text(self.stage, art) || !on().all(bae_draw::effects::is_soft) || !items.is_empty();
        let drawn = match as_items || active {
            true => self.undimmed(art),
            false => Vec::new(),
        };
        let pictures = Pictures::of(&drawn);
        let nothing = match as_items {
            true => drawn.is_empty(),
            false => active && pictures.below.is_empty() && pictures.above.is_empty(),
        };
        if nothing {
            return false;
        }
        let begun = (self.out.len(), self.now.clone(), self.lost.len());
        self.flags(view);
        self.line("0 Ae");
        self.line("u");
        let mut done = true;
        if as_items {
            done = self.items(&drawn);
        } else {
            pictures.below.iter().for_each(|p| self.effect_picture(p));
            if !pictures.alone {
                let before = std::mem::take(&mut self.out);
                self.itself_bare(art, view, itself, to);
                self.line("9 () XW");
                let drawn = std::mem::replace(&mut self.out, before);
                self.out.extend(without_names(&drawn));
            }
            pictures.above.iter().for_each(|p| self.effect_picture(p));
        }
        self.line("U");
        self.seen(view, "6 () XW");
        // (What holds then holds for the next one, too.)
        let now = self.now.clone();
        // (What is lost of it is said once.)
        let lost = self.lost.len();
        let mut made_of = Vec::new();
        if done {
            let before = std::mem::take(&mut self.out);
            self.itself_bare(art, view, itself, to);
            made_of = std::mem::replace(&mut self.out, before);
            if !as_items {
                self.lost.truncate(lost);
            }
        }
        if made_of.is_empty() {
            self.out.truncate(begun.0);
            self.now = begun.1;
            self.lost.truncate(begun.2);
            return false;
        }
        self.out.extend(commented(&made_of));
        self.now = now;
        let square = bae_vector::kurbo::Rect::new(-50.0, -50.0, 50.0, 50.0).to_path(0.1);
        let mut lines = Vec::with_capacity(items.len());
        for item in &items {
            let found = [false, true].map(|stroke| Some(item).filter(|i| i.stroke == stroke));
            let how = (item.opacity, item.blend);
            let (coat, want) = self.paint(view, None, found, how, &square, Affine::IDENTITY);
            lines.push((item, want.of_look(item.stroke, self.cmyk, &coat)));
        }
        let contents = Item::above_contents(view, &items);
        let whole = whole(view);
        let look = appearance::look_of(&lines, &all, whole, &apart(view), self.cmyk, contents);
        let name = self.looks.name(look);
        self.line(&format!("1 ({name}) XW"));
        true
    }

    /// It itself, as if nothing was done to the whole of it.
    fn itself_bare(
        &mut self,
        art: &PrimPath,
        view: &PrimView<'_>,
        own: Option<&Own<'p>>,
        to: Affine,
    ) {
        self.bare = true;
        self.itself(art, view, own, to);
        self.bare = false;
    }

    /// Writes what is drawn, the lowest first. `false`: some of it cannot be written.
    fn items(&mut self, items: &[DrawItem]) -> bool {
        let slots: Vec<usize> = (2..SLOTS).collect();
        for item in items {
            let (path, rgb, seen, stroke) = match item {
                DrawItem::Image(image) => {
                    self.effect_picture(&(image.clone(), f64::from(image.opacity), 0));
                    continue;
                }
                DrawItem::Layer(layer) => {
                    if layer.clip.is_some() || layer.mask.is_some() {
                        return false;
                    }
                    let blend = BLENDS.iter().position(|b| *b == layer.blend).unwrap_or(0);
                    if let [DrawItem::Image(image)] = layer.items.as_slice() {
                        let opacity = f64::from(layer.opacity * image.opacity);
                        self.effect_picture(&(image.clone(), opacity, blend));
                        continue;
                    }
                    self.line("0 Ae");
                    self.line("u");
                    if !self.items(&layer.items) {
                        return false;
                    }
                    self.line("U");
                    self.line(&format!(
                        "{blend} {} 0 2 0 Xy",
                        number(layer.opacity.into())
                    ));
                    self.line("0 0 Xd");
                    self.line("6 () XW");
                    continue;
                }
                DrawItem::Fill(f) => match f.brush {
                    Brush::Solid(rgba) => (f.transform * &f.path, rgba, f.opacity, None),
                    _ => return false,
                },
                DrawItem::Stroke(s) => match (&s.brush, &s.outline) {
                    (Brush::Solid(rgba), None) => {
                        let wide = s.style.width * s.transform.determinant().abs().sqrt();
                        let style = StrokeStyle {
                            width: wide,
                            ..s.style.clone()
                        };
                        (s.transform * &s.path, *rgba, s.opacity, Some(style))
                    }
                    _ => return false,
                },
            };
            let [r, g, b, a] = rgb.map(f64::from);
            let ink = match self.cmyk {
                true => Ink::Cmyk(plain_inks([r, g, b])),
                false => Ink::Rgb([r, g, b]),
            };
            let mut want = self.now.clone();
            want.line(&ink.line(stroke.is_some()));
            want.line(&format!("0 {} 0 0 0 Xy", number(a * f64::from(seen))));
            if let Some(style) = &stroke {
                want.line(&stroke_line(style));
            }
            let even = matches!(item, DrawItem::Fill(f) if f.rule == FillRule::EvenOdd);
            want.line(if even { "1 XR" } else { "0 XR" });
            self.hold(&want, &slots);
            let coat = Coat {
                fill: stroke.is_none(),
                stroke: stroke.is_some(),
                gradients: Vec::new(),
            };
            let outline = drawing::outline_of(&path);
            let contours: Vec<&Contour> = outline.contours.iter().collect();
            if !contours.is_empty() {
                self.outlines(&contours, Affine::IDENTITY, &coat, false, false);
            }
        }
        true
    }

    /// What an effect draws.
    fn effect_picture(&mut self, (image, opacity, blend): &(ImageDraw, f64, usize)) {
        self.line(&format!("{blend} {} 0 0 0 Xy", number(*opacity)));
        let picture = &image.picture;
        let to = UP * image.transform;
        let lines = write::raster("Effect", picture.size(), picture.pixels(), to);
        self.out.extend(lines);
    }

    /// One outline of a clipping path.
    fn clip(&mut self, contour: &Contour, to: Affine) {
        self.line(&format!("{} As", contour.anchors.len()));
        self.contour(contour, to);
        ["h", "W", "n"].iter().for_each(|l| self.line(l));
    }

    /// How the fills and strokes of a path of the file are painted there.
    fn kept<'w>(&self, own: &Own<'p>, was: PrimView<'w>) -> Option<Kept<'w>> {
        let there = place::in_drawing(&self.was.stage, &own.path);
        let mut kept = Kept {
            lines: Vec::new(),
            was,
            there,
        };
        // The paths that draw it, and whether each is filled and has a stroke.
        fn drawn<'q>(part: &'q Part, out: &mut Vec<&'q Part>) {
            match part.kind {
                PartKind::Path | PartKind::Compound => out.push(part),
                _ => part.parts.iter().for_each(|p| drawn(p, out)),
            }
        }
        let mut parts = Vec::new();
        match own.part.kind {
            PartKind::Path | PartKind::Compound => parts.push(own.part),
            PartKind::Styled => own.part.parts.iter().for_each(|p| drawn(p, &mut parts)),
            _ => return None,
        }
        let mut lines = own.before.clone();
        let mut at = own.part.all.start;
        let mut found: [Vec<Lines>; 2] = [Vec::new(), Vec::new()];
        for part in parts {
            let (text, _) = image::split(&self.data[at..part.about.start]);
            at = part.about.start;
            let mut paints = "";
            for line in text.split(['\r', '\n']) {
                let bare = line.strip_prefix("%_").filter(|_| own.commented);
                let line = bare.unwrap_or(line);
                lines.line(line);
                if ["f", "F", "s", "S", "b", "B"].contains(&line) {
                    paints = match line {
                        "f" | "F" => "f",
                        "s" | "S" => "s",
                        _ => "fs",
                    };
                }
            }
            for (which, op) in ["f", "s"].iter().enumerate() {
                if paints.contains(op) {
                    found[which].insert(0, lines.clone());
                }
            }
        }
        let items = Item::all(&kept.was);
        for (which, lines) in found.into_iter().enumerate() {
            let own: Vec<&Item> = items
                .iter()
                .filter(|i| i.stroke == (which == 1) && i.visible)
                .collect();
            if own.len() == lines.len() {
                let names = own.into_iter().map(|i| i.name.clone());
                kept.lines.extend(names.zip(lines));
            }
        }
        Some(kept)
    }

    /// What is said about a path once it is drawn. `same`: its outline and what it is painted with
    /// are what they were.
    fn about_path(
        &mut self,
        view: &PrimView<'_>,
        was: Option<(&Own<'p>, PrimView<'_>)>,
        same: bool,
    ) {
        let Some((own, was)) = was else {
            if let Some(name) = name(view) {
                let name = name.to_owned();
                self.dictionary(&name);
            }
            return;
        };
        // (What a live shape says of its size is no longer so, nor where its gradient was: that is
        // said with the gradient.)
        let gone: &[&[u8]] = match same {
            true => &[],
            false => &[b"ai::LiveShape", b"(CAIGradientTformMatrix)"],
        };
        self.about_again(own, name(&was), name(view), gone);
    }

    /// What is said about an object of the file, with another name if it has one now, and without
    /// what says one of `gone`. All else stays, whatever it is.
    fn about_again(&mut self, own: &Own<'p>, was: Option<&str>, now: Option<&str>, gone: &[&[u8]]) {
        let mut lines = self.lines(own, own.part.about.clone()).into_owned();
        if !gone.is_empty() {
            lines = without_entries(&lines, gone);
        }
        if was != now {
            let id = now.map(|name| self.names.of(name));
            lines = renamed(&lines, id.as_deref());
        }
        self.say(&lines);
    }

    /// Whether `item` is painted with what it was painted with: maybe with a color that has a name
    /// there, or a pattern.
    fn same_paint(&self, view: &PrimView<'_>, was: &PrimView<'_>, item: &str) -> bool {
        let pattern = |stage: &Stage, view: &PrimView<'_>| {
            let pattern = view.value(&look::attr(item, "pattern"))?.as_prim_ref()?;
            let name = stage.prim(pattern)?.value("name")?.as_str()?.to_owned();
            Some(name)
        };
        let same = |what: &&str| {
            let attr = look::attr(item, what);
            same_value(view.static_value(&attr), was.static_value(&attr))
        };
        let all = ["kind", "color", "ink", "swatch", "tint", "pattern"];
        let swatch = |stage: &Stage, view: &PrimView<'_>| self.swatch(stage, view, item);
        all.iter().all(same)
            && pattern(self.stage, view) == pattern(&self.was.stage, was)
            && self.same_patterns(view, was)
            && swatch(self.stage, view) == swatch(&self.was.stage, was)
    }

    /// The color of `item`, and its inks.
    fn color(&self, view: &PrimView<'_>, item: &str) -> ([f64; 3], Option<[f64; 4]>) {
        let of = |what: &str| view.value(&look::attr(item, what));
        let (color, ink) = (of("color"), of("ink"));
        let rgb = match color {
            Some(Value::Color([r, g, b, _])) => [*r, *g, *b],
            _ => [0.5; 3],
        };
        let inks = match ink {
            Some(Value::FloatList(v)) => <[f64; 4]>::try_from(v.as_slice()).ok(),
            _ => None,
        };
        (rgb, inks)
    }

    /// The gradient of `item` where it is in the drawing.
    fn gradient(view: &PrimView<'_>, item: &str, to: Affine) -> Gradient {
        let of = |what: &str| view.value(&look::attr(item, what));
        let number = |what: &str| of(what).and_then(Value::as_f64).unwrap_or(0.0);
        let two = |what: &str, or: [f64; 2]| match of(what) {
            Some(Value::Vec2(v)) => *v,
            _ => or,
        };
        let point = |[x, y]: [f64; 2]| Point::new(x, y);
        let kind = match of("gradient_type").and_then(Value::as_str) {
            Some("radial" | "freeform") => GradientKind::Radial {
                highlight_length: number("highlight_length"),
                highlight_angle: number("highlight_angle"),
            },
            _ => GradientKind::Linear,
        };
        let [w, h] = two("gradient_scale", [100.0; 2]).map(|v| v / 100.0);
        let turn = Affine::rotate(number("gradient_rotation").to_radians());
        Gradient {
            kind,
            start: point(two("start_point", [0.0; 2])),
            end: point(two("end_point", [100.0, 0.0])),
            stops: Vec::new(),
            transform: to * turn * Affine::scale_non_uniform(w, h),
        }
    }

    /// How a path is painted that is drawn along `outline`, with this fill and this stroke, and
    /// the lines that say it. `kept`: how it was in the file.
    fn paint(
        &mut self,
        view: &PrimView<'_>,
        kept: Option<&Kept<'_>>,
        found: [Option<&Item>; 2],
        (opacity, blend): (f64, usize),
        outline: &BezPath,
        to: Affine,
    ) -> (Coat, Lines) {
        let mut want = self.now.clone();
        let mut coat = Coat {
            fill: found[0].is_some(),
            stroke: found[1].is_some(),
            gradients: Vec::new(),
        };
        let has_brush = found[1].is_some_and(|item| item.brush.is_some());
        let has_arrow = found[1].map_or([false; 2], |i| i.arrows.each_ref().map(Option::is_some));
        let found = found.map(|item| item.map(|i| i.name.as_str()));
        for (which, item) in found.iter().enumerate() {
            let Some(item) = item else { continue };
            let of = |what: &str| view.value(&look::attr(item, what));
            let on = |what: &str| u8::from(flag(view, &look::attr(item, what), false));
            want.line(&format!("{} {}", on("overprint"), ["O", "R"][which]));
            let kind = of("kind").and_then(Value::as_str).unwrap_or("none");
            if kind == "gradient" {
                let name = self.ramps.name(Ramp::read(view, item, self.cmyk));
                let gradient = Self::gradient(view, item, to);
                let covered = match which {
                    1 => Some(ramps::stroked(outline, &stroke_style(view, item))),
                    _ => None,
                };
                let on = covered.as_ref().unwrap_or(outline);
                let canvas = Affine::translate(self.ruler.unwrap_or_default());
                let lines = ramps::laid(&gradient, &name, on, which == 1, UP, canvas);
                coat.gradients.extend(lines);
                continue;
            }
            let same = kept.filter(|kept| self.same_paint(view, &kept.was, item));
            let own = same.and_then(|kept| {
                let (_, lines) = kept.lines.iter().find(|(name, _)| name == item)?;
                let line = lines.get([FILL, STROKE][which], self.cmyk);
                if kind != "pattern" {
                    return Some(line.to_owned());
                }
                // (It goes with the object.)
                let at = |view: &PrimView<'_>| match view.value(&look::attr(item, "pattern_at")) {
                    Some(Value::FloatList(v)) => {
                        Some(Affine::new(<[f64; 6]>::try_from(v.as_slice()).ok()?))
                    }
                    _ => None,
                };
                let there = kept.there * at(&kept.was)?;
                let by = to * at(view)? * there.inverse();
                by.is_finite()
                    .then(|| Move::new(by, self.ruler).pattern(line))?
            });
            let line = own.unwrap_or_else(|| {
                if kind == "pattern" {
                    if let Some(line) = self.pattern_line(view, item, to, which == 1) {
                        return line;
                    }
                    self.lose(LostKind::Paint, name(view));
                }
                if let Some(swatch) = self.swatch(self.stage, view, item) {
                    return swatch.line(which == 1);
                }
                let (rgb, inks) = self.color(view, item);
                let ink = match self.cmyk {
                    true => Ink::Cmyk(inks.unwrap_or_else(|| plain_inks(rgb))),
                    false => Ink::Rgb(rgb),
                };
                ink.line(which == 1)
            });
            want.line(&line);
        }
        want.line(&format!("{blend} {} 0 0 0 Xy", number(opacity)));
        if let Some(item) = found[1] {
            let of = |what: &str| view.value(&look::attr(item, what));
            let says = |what: &&str| match of(what) {
                Some(_) if **what == *"brush" && has_brush => false,
                Some(_) if **what == *"arrow_start" && has_arrow[0] => false,
                Some(_) if **what == *"arrow_end" && has_arrow[1] => false,
                Some(Value::String(v)) => !v.is_empty(),
                Some(Value::FloatList(v)) => !v.is_empty(),
                Some(Value::Bool(v)) => *v,
                Some(Value::Enum(v)) => v != "within",
                other => other.is_some(),
            };
            let not_written = [
                "profile",
                "arrow_start",
                "arrow_end",
                "brush",
                "gradient_along",
            ];
            // (How the data say these is not known.)
            let scaled = |which: usize, what: &str| {
                let scale = of(what).and_then(Value::as_f64);
                has_arrow[which] && scale.is_some_and(|v| (v - 100.0).abs() > 1e-9)
            };
            let other_arrows = scaled(0, "arrow_start_scale")
                || scaled(1, "arrow_end_scale")
                || has_arrow.contains(&true) && of("arrow_beyond") == Some(&Value::Bool(true));
            if other_arrows || not_written.iter().any(says) {
                self.lose(LostKind::Stroke, name(view));
            }
            want.line(&stroke_line(&stroke_style(view, item)));
        }
        let even = found[0].as_ref().is_some_and(|item| {
            let rule = view.value(&look::attr(item, "fill_rule"));
            rule.and_then(Value::as_str) == Some("even_odd")
        });
        want.line(if even { "1 XR" } else { "0 XR" });
        (coat, want)
    }

    /// A contour from its first anchor on; closed, it ends there.
    fn contour(&mut self, contour: &Contour, to: Affine) {
        let at = |p: [f64; 2], by: [f64; 2]| {
            let p = to * Point::new(p[0] + by[0], p[1] + by[1]);
            format!("{} {}", number(p.x), number(-p.y))
        };
        let all = &contour.anchors;
        let none = [0.0; 2];
        self.line(&format!("{} m", at(all[0].at, none)));
        let last = if contour.closed {
            all.len()
        } else {
            all.len() - 1
        };
        for i in 0..last {
            let (from, next) = (&all[i], &all[(i + 1) % all.len()]);
            let end = at(next.at, none);
            // (A small letter: the handles there are in one line.)
            let op = |op: &str| match next.smooth {
                true => op.to_lowercase(),
                false => op.to_owned(),
            };
            let line = match (from.out == none, next.into == none) {
                (true, true) => format!("{end} {}", op("L")),
                (true, false) => format!("{} {end} {}", at(next.at, next.into), op("V")),
                (false, true) => format!("{} {end} {}", at(from.at, from.out), op("Y")),
                (false, false) => {
                    let (a, b) = (at(from.at, from.out), at(next.at, next.into));
                    format!("{a} {b} {end} {}", op("C"))
                }
            };
            self.line(&line);
        }
    }
}

/// The lines of an object that is locked or hidden, or not any more: as Illustrator writes it, that
/// is said before it begins, for what is in it `inside` says what still holds, and it is said again
/// where the object itself is (`Styled`: in comments) once what it draws has ended.
fn with_flags(
    lines: &[u8],
    kind: PartKind,
    new: [String; 2],
    inside: impl Fn(usize) -> Option<String>,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(lines.len() + 40);
    let put = |out: &mut Vec<u8>, line: &str| {
        out.extend_from_slice(line.as_bytes());
        out.push(b'\r');
    };
    // (`None`: all of it is said.)
    let mut depth = Some(0);
    let mut ended = false;
    for line in lines.split_inclusive(|b| *b == b'\r') {
        let text = line.trim_ascii();
        let comment = text.starts_with(b"%_");
        let Some(deep) = depth.filter(|_| !comment) else {
            out.extend_from_slice(line);
            continue;
        };
        let is_flag = text.ends_with(b" A") || text.ends_with(b" Xw");
        if deep == 0 && !ended && is_flag {
            continue;
        }
        out.extend_from_slice(line);
        match text {
            b"u" | b"q" | b"*u" => {
                if deep == 0 {
                    (0..2).filter_map(&inside).for_each(|l| put(&mut out, &l));
                }
                depth = Some(deep + 1);
            }
            b"U" | b"Q" | b"*U" => {
                depth = Some(deep - 1);
                ended = deep == 1;
            }
            _ if deep > 0 => {}
            _ if ended && text.ends_with(b" XW") => {
                let mark = if kind == PartKind::Styled { "%_" } else { "" };
                new.iter()
                    .for_each(|l| put(&mut out, &format!("{mark}{l}")));
                depth = None;
            }
            _ if ended => {}
            _ if text.ends_with(b" m") || text.starts_with(b"/") || text.starts_with(b"%AI5_") => {
                depth = None;
            }
            _ => {}
        }
    }
    out
}

/// Whether there is a text in it, or something of which that is not known.
fn has_text(stage: &Stage, art: &PrimPath) -> bool {
    let view = stage.prim(art);
    let is = view.is_some_and(|v| v.is_a(&PrimType::ART_TEXT) || v.value("live:kind").is_some());
    is || query::artwork(stage, art)
        .iter()
        .any(|a| has_text(stage, a))
}

/// How a stroke is drawn, but for its color.
fn stroke_line(style: &StrokeStyle) -> String {
    let cap = match style.cap {
        LineCap::Butt => 0,
        LineCap::Round => 1,
        LineCap::Projecting => 2,
    };
    let join = match style.join {
        LineJoin::Miter => 0,
        LineJoin::Round => 1,
        LineJoin::Bevel => 2,
    };
    let dashes = style.dashes.iter().take(6);
    let dashes: String = dashes.map(|v| number(*v) + " ").collect();
    format!(
        "{cap} J {join} j {} w {} M [{dashes}]{} d",
        number(style.width),
        number(style.miter_limit),
        number(style.dash_offset),
    )
}

/// The next line of `lines`, from `at` on: up to its end, what ends it, and the pixels that come
/// after it.
fn line_at(lines: &[u8], at: usize) -> [usize; 3] {
    let rest = &lines[at..];
    let end = rest.iter().position(|b| matches!(b, b'\r' | b'\n'));
    let end = end.map_or(lines.len(), |end| at + end);
    let ends = if lines[end..].starts_with(b"\r\n") {
        2
    } else {
        1
    };
    let next = (end + ends).min(lines.len());
    let line = lines[at..end]
        .strip_prefix(b"%_")
        .unwrap_or(&lines[at..end]);
    let long = line.strip_prefix(b"%%BeginData: ").and_then(|long| {
        let long = std::str::from_utf8(long).ok()?.trim().parse::<usize>();
        // (The length counts a line end of two where there is one.)
        let past = next.checked_add(long.ok()?.saturating_sub(2))?;
        let close = parts::find(lines, past, b"%%EndData")?;
        Some(
            close
                - if lines[..close].ends_with(b"%_") {
                    2
                } else {
                    0
                },
        )
    });
    [end, next, long.unwrap_or(next)]
}

/// `lines` as comments. (Pixels are no lines.)
fn commented(lines: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(lines.len() + lines.len() / 8);
    let mut at = 0;
    while at < lines.len() {
        let [_, _, next] = line_at(lines, at);
        if !lines[at..].starts_with(b"%_") {
            out.extend_from_slice(b"%_");
        }
        out.extend_from_slice(&lines[at..next]);
        at = next;
    }
    out
}

/// The lines of `part` in `range`, all of it in comments, as if they were in none. What is a comment
/// anyhow stays one: dictionaries, and what objects with a look in it are made of.
fn uncommented(data: &[u8], part: &Part, range: Range<usize>) -> Vec<u8> {
    fn made_of(part: &Part, out: &mut Vec<Range<usize>>) {
        out.extend(part.own.iter().map(|own| own.all.clone()));
        part.parts.iter().for_each(|p| made_of(p, out));
    }
    let mut stays = Vec::new();
    made_of(part, &mut stays);
    let lines = &data[..range.end];
    let mut out = Vec::with_capacity(range.len());
    let mut at = range.start;
    let mut deep = 0;
    while at < range.end {
        if let Some(stays) = stays.iter().find(|s| s.start == at && s.end > at) {
            let end = stays.end.min(range.end);
            out.extend_from_slice(&lines[at..end]);
            at = end;
            continue;
        }
        let [end, _, next] = line_at(lines, at);
        let line = &lines[at..end];
        let bare = line.strip_prefix(b"%_").unwrap_or(line);
        let is_dictionary = deep > 0 || bare == b"/ArtDictionary :";
        if !is_dictionary {
            out.extend_from_slice(&lines[at + line.len() - bare.len()..next]);
            at = next;
            continue;
        }
        out.extend_from_slice(&lines[at..next]);
        at = next;
        deep += parts::entered(bare);
        if bare.ends_with(b"/ASCII85Decode ,") {
            // (Any characters are in there.)
            let end = parts::find(lines, at, b"~>").unwrap_or(range.end);
            out.extend_from_slice(&lines[at..end]);
            at = end;
        }
        if deep <= 0 {
            deep = 0;
            // The empty comment after it.
            let [end, _, next] = line_at(lines, at.min(range.end));
            if lines.get(at..end) == Some(b"%_".as_slice()) {
                out.extend_from_slice(&lines[at..next]);
                at = next;
            }
        }
    }
    out
}

/// What is said about an object, with this name in its dictionary, or without any.
fn renamed(lines: &[u8], id: Option<&str>) -> Vec<u8> {
    let said = id.map(|id| format!("%_/XMLUID : ({id}) ; (AI10_ArtUID) ,\r").into_bytes());
    let said = said.unwrap_or_default();
    let was = xml_id(lines).map(|was| [b"%_/XMLUID : (", was, b") ;"].concat());
    let at = was.and_then(|was| lines.windows(was.len()).rposition(|w| w == was.as_slice()));
    if let Some(at) = at {
        let [_, next, _] = line_at(lines, at);
        return [&lines[..at], &said, &lines[next..]].concat();
    }
    let begin = b"%_/ArtDictionary :";
    match lines.starts_with(begin) {
        true => {
            let [_, next, _] = line_at(lines, 0);
            [&lines[..next], &said, &lines[next..]].concat()
        }
        false if said.is_empty() => lines.to_vec(),
        false => [&begin[..], b"\r", &said, b"%_;\r%_\r", lines].concat(),
    }
}

/// What is said about an object without the parts of its dictionary that have one of `marks`.
fn without_entries(lines: &[u8], marks: &[&[u8]]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::with_capacity(lines.len());
    let (mut at, mut deep) = (0, 0);
    // Where the part that is being read begins.
    let mut from = 0;
    while at < lines.len() {
        let [end, _, next] = line_at(lines, at);
        let line = &lines[at..end];
        let was = deep;
        deep += parts::entered(line.strip_prefix(b"%_").unwrap_or(line));
        if was < 2 {
            from = out.len();
        }
        out.extend_from_slice(&lines[at..next]);
        at = next;
        let has = |mark: &&[u8]| out[from..].windows(mark.len()).any(|w| w == *mark);
        if was > 0 && deep == 1 && marks.iter().any(has) {
            out.truncate(from);
        }
    }
    out
}

/// `lines` without the names of what is in them, which are those of what is made of them.
fn without_names(lines: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(lines.len());
    let mut at = 0;
    while at < lines.len() {
        let [end, _, next] = line_at(lines, at);
        let line = &lines[at..end];
        let is_name = line.starts_with(b"%_/XMLUID : (") && line.ends_with(b"(AI10_ArtUID) ,");
        let is_id = line.starts_with(b"%_(") && line.ends_with(b"RawDataUUID) ,");
        if !is_name && !is_id {
            out.extend_from_slice(&lines[at..next]);
        }
        at = next;
    }
    out
}

/// Whether it is isolated, and knocks out, as the data say it.
fn apart(view: &PrimView<'_>) -> String {
    let knockout = view.value("knockout").and_then(Value::as_str) == Some("on");
    let isolated = u8::from(flag(view, "isolated", false));
    format!("{isolated} {}", if knockout { 1 } else { 2 })
}

/// Whether nothing is done to all of it: it is not seen through.
fn is_plain(view: &PrimView<'_>) -> bool {
    let knockout = view.value("knockout").and_then(Value::as_str) == Some("on");
    whole(view) == (1.0, 0) && !flag(view, "isolated", false) && !knockout
}

/// The name in what is said about an object, as it is written there: not that of a mask in it.
fn xml_id(about: &[u8]) -> Option<&[u8]> {
    let mut deep = 0;
    for line in about.split(|b| matches!(b, b'\r' | b'\n')) {
        let line = line.strip_prefix(b"%_").unwrap_or(line);
        match line {
            b"X=" => deep += 1,
            b"X+" => deep -= 1,
            line if deep == 0 => {
                let id = line.strip_prefix(b"/XMLUID : (");
                let end = id.and_then(|id| id.windows(3).position(|w| w == b") ;"));
                if let Some((id, end)) = id.zip(end) {
                    return Some(&id[..end]);
                }
            }
            _ => {}
        }
    }
    None
}

/// From where to where on `curves` a text runs: 1.5 is the middle of the second one. `margins`: how
/// far from the beginning, and beyond the end.
fn range_of(curves: &[[Point; 4]], closed: bool, margins: [f64; 2], flipped: bool) -> [f64; 2] {
    let all: Vec<CubicBez> = curves
        .iter()
        .map(|[a, b, c, d]| CubicBez::new(*a, *b, *c, *d))
        .collect();
    let long: Vec<f64> = all.iter().map(|c| c.arclen(1e-3)).collect();
    let whole: f64 = long.iter().sum();
    let before: Vec<f64> = long
        .iter()
        .scan(0.0, |sum, long| Some(std::mem::replace(sum, *sum + long)))
        .collect();
    // The other way round it begins at the other end.
    let [from, to] = match flipped {
        true => [-margins[1], whole - margins[0]],
        false => [margins[0], whole + margins[1]],
    };
    let more = if closed && from < 0.0 { whole } else { 0.0 };
    let (from, to) = (from + more, to + more);
    let at = |mut far: f64| {
        // (Farther round than where it began: Illustrator counts on.)
        if closed && far > whole + 1e-6 && whole > 0.0 {
            let more = far - whole;
            for (i, (curve, long)) in all.iter().zip(&long).enumerate() {
                if more < long + before[i] {
                    let t = curve.inv_arclen((more - before[i]).max(0.0), 1e-3);
                    return (all.len() + i) as f64 + t - 0.01;
                }
            }
        }
        for (i, (curve, long)) in all.iter().zip(&long).enumerate() {
            if far < *long {
                return i as f64 + curve.inv_arclen(far.max(0.0), 1e-3);
            }
            far -= long;
        }
        // (Closed, it stops just before where it began, as in Illustrator.)
        all.len() as f64 - if closed { 0.01 } else { 0.0 }
    };
    [at(from), at(to)]
}

/// The box a text is in, or the path it runs along.
#[derive(Debug, PartialEq)]
struct Around {
    contours: Vec<Contour>,
    /// To the text's own coordinates.
    to: Affine,
}

impl Around {
    /// `None`: it is at a point.
    fn of(stage: &Stage, art: &PrimPath, text: &TextDocument) -> Option<Self> {
        if let Some(line) = Self::line(stage, art) {
            return Some(line);
        }
        let [w, h] = text.box_size?;
        let [x, y] = text.box_position.unwrap_or([-w / 2.0, -h / 2.0]);
        // (From below on the left, as Illustrator draws it.)
        let corners = [[x, y + h], [x, y], [x + w, y], [x + w, y + h]];
        let box_of = Contour {
            closed: true,
            anchors: corners.map(Anchor::corner).to_vec(),
        };
        Some(Around {
            contours: vec![box_of],
            to: Affine::IDENTITY,
        })
    }

    /// The path in it, if it is no plain box.
    fn line(stage: &Stage, art: &PrimPath) -> Option<Self> {
        let mut inside = stage.children(art);
        inside.retain(|c| stage.prim(c).is_some_and(|v| v.is_a(&PrimType::ART_PATH)));
        let line = stage.prim(inside.first()?)?;
        let mut contours = shape::outline(&line)?.contours;
        contours.retain(|c| c.anchors.len() > 1);
        Some(Around {
            contours,
            to: Placed::of(&line).matrix(),
        })
    }

    /// The curves of the first of it, and whether that comes back to where it begins.
    fn curves(&self, to: Affine) -> (Vec<[Point; 4]>, bool) {
        let Some(contour) = self.contours.first() else {
            return (Vec::new(), false);
        };
        let to = to * self.to;
        let at = |p: [f64; 2], by: [f64; 2]| to * Point::new(p[0] + by[0], p[1] + by[1]);
        let all = &contour.anchors;
        let last = all.len() - usize::from(!contour.closed);
        let curve = |i: usize| {
            let (a, b) = (&all[i], &all[(i + 1) % all.len()]);
            [
                at(a.at, [0.0; 2]),
                at(a.at, a.out),
                at(b.at, b.into),
                at(b.at, [0.0; 2]),
            ]
        };
        ((0..last).map(curve).collect(), contour.closed)
    }
}

/// A text of the drawing at `to`, on the canvas.
fn illustrator_text(text: &TextDocument, to: Affine) -> IllustratorText {
    let [a, b, c, d, x, y] = to.as_coeffs();
    IllustratorText {
        document: text.clone(),
        position: [x, y],
        axes: [[a, b], [c, d]],
        on_path: None,
        shape: Vec::new(),
        unread: Vec::new(),
    }
}

/// The line of a stroke, without what only its appearance has.
fn stroke_style(view: &PrimView<'_>, item: &str) -> StrokeStyle {
    let of = |what: &str| view.value(&look::attr(item, what));
    let float = |what: &str, or: f64| of(what).and_then(Value::as_f64).unwrap_or(or);
    StrokeStyle {
        width: float("width", 1.0),
        cap: match of("line_cap").and_then(Value::as_str) {
            Some("round") => LineCap::Round,
            Some("projecting") => LineCap::Projecting,
            _ => LineCap::Butt,
        },
        join: match of("line_join").and_then(Value::as_str) {
            Some("round") => LineJoin::Round,
            Some("bevel") => LineJoin::Bevel,
            _ => LineJoin::Miter,
        },
        miter_limit: float("miter_limit", 10.0),
        dashes: match of("dashes") {
            Some(Value::FloatList(v)) => v.to_vec(),
            _ => Vec::new(),
        },
        dash_offset: float("dash_offset", 0.0),
        ..StrokeStyle::default()
    }
}

fn flag(view: &PrimView<'_>, attr: &str, or: bool) -> bool {
    match view.value(attr) {
        Some(Value::Bool(v)) => *v,
        _ => or,
    }
}

fn name<'v>(view: &PrimView<'v>) -> Option<&'v str> {
    let name = view.value("name").and_then(Value::as_str);
    name.map(str::trim).filter(|n| !n.is_empty())
}

/// The opacity of all of it, 0 to 1, and the number of its blending mode.
fn whole(view: &PrimView<'_>) -> (f64, usize) {
    let opacity = view.value("transform:opacity").and_then(Value::as_f64);
    let blend = view.value("blend_mode").and_then(Value::as_str);
    let blend = BLENDS.iter().position(|b| blend == Some(blend_token(*b)));
    (opacity.unwrap_or(100.0) / 100.0, blend.unwrap_or(0))
}

/// Inks for a color somebody gave an object of a CMYK drawing without any: those that look like it.
pub(super) fn plain_inks(rgb: [f64; 3]) -> [f64; 4] {
    crate::rgb_to_ink(rgb)
}

/// The kinds of what was lost, with how many there are of each.
pub fn count_lost(lost: &[Lost]) -> BTreeMap<LostKind, usize> {
    let mut out = BTreeMap::new();
    for one in lost {
        *out.entry(one.what).or_default() += 1;
    }
    out
}
