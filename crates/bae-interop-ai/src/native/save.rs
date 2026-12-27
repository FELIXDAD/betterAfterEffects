//! A drawing as Illustrator's own data again. The data it was opened from are read once more: what
//! is still as it was is written as it was, byte for byte, whatever is in it. What was changed is
//! written anew, and of that only what changed: a group that got another object keeps the others.
//!
//! The data say of every object only what is another than of the one before it (`1 w`, `0 Xw`).
//! [`Lines`] follows both: what was so where an object stood, and what is so where it is
//! written now; what differs is said before it.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use bae_draw::place::{self, Placed};
use bae_draw::{look, query, shape};
use bae_model::making::{create, ensure_folder};
use bae_model::outline::Contour;
use bae_model::{AuthorId, PrimPath, PrimType, PrimView, Stage, Value};
use bae_vector::kurbo::{Affine, Point, Vec2};

use super::drawing::{self, OpenedDrawing, Ranges};
use super::engine::Engine;
use super::image;
use super::look::BLENDS;
use super::moved::Move;
use super::parts::{self, Part, PartKind};
use super::setup::Setup;
use super::write::{Ids, number, string};
use crate::import::blend_token;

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
    /// Only the topmost fill and stroke are there.
    Look,
    /// It is grey.
    Paint,
    Mask,
    /// Artboards, units, bleed or resolution are as they were.
    Document,
}

/// `drawing` with what was not changed since it was opened from `packed`: Illustrator's own data
/// as they are in the file. `Err`: why not.
pub(crate) fn save(
    stage: &Stage,
    drawing: &PrimPath,
    packed: &[u8],
) -> Result<SavedDrawing, &'static str> {
    let data = super::unpack(packed).ok_or("it has no data of Illustrator's")?;
    let cut = parts::cut(&data).ok_or("its data are of another kind")?;
    let (opened, ranges) = drawing::read(&data, &cut);
    let was = Was::new(opened, &cut.layers, ranges, &data).ok_or("it cannot be opened again")?;
    // The names that are in the data already.
    let mut names = Ids::default();
    let text = String::from_utf8_lossy(&data);
    let ids = text.split("/XMLUID : (").skip(1);
    ids.filter_map(|after| Some(after.split_once(')')?.0))
        .for_each(|id| names.taken(id));
    let setup = |stage: &Stage, drawing: &PrimPath| {
        Setup::of(stage, drawing).ok_or("there is no such drawing")
    };
    let before = setup(&was.stage, &was.drawing)?;
    let now = setup(stage, drawing)?;
    let head = now.write(&before, &data[cut.head.clone()]);
    let document = (now != before && !now.is_said_in(&head)).then_some(Lost {
        what: LostKind::Document,
        object: None,
    });
    let mut out = Save {
        stage,
        cmyk: was.cmyk,
        data: &data,
        was: Rc::new(was),
        out: head,
        now: Lines::default(),
        names,
        lost: document.into_iter().collect(),
        ruler: super::look::ruler(&String::from_utf8_lossy(&data[cut.head.clone()])),
        texts: None,
    };
    for layer in query::layers(stage, drawing).iter().rev() {
        out.art(layer, Affine::IDENTITY);
    }
    out.out.extend_from_slice(&data[cut.tail]);
    if let Some(Some(texts)) = &out.texts {
        texts.write(&mut out.out);
    }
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

/// The lines that hold now. `None`: as at the beginning of a layer.
#[derive(Clone, Debug, Default, PartialEq)]
struct Lines([Option<Arc<str>>; SLOTS]);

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
    /// Follows a line that is not in a comment. Whether it says something of this kind.
    fn line(&mut self, line: &str) -> bool {
        let operator = line.rsplit_once(' ').map_or(line, |(_, op)| op);
        if let Some(slot) = slot(operator) {
            self.0[slot] = Some(line.into());
            return true;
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
        let usual = match slot {
            FILL if cmyk => "0 0 0 1 k",
            STROKE if cmyk => "0 0 0 1 K",
            _ => USUAL[slot],
        };
        self.0[slot].as_deref().unwrap_or(usual)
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
        let made = stage.transact(&author, "Open", |tx| {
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
            follow(layer, data, &mut state, &mut parts);
        }
        let mut objects = HashMap::new();
        let mut open = query::layers(&stage, &drawing);
        while let Some(path) = open.pop() {
            open.extend(query::artwork(&stage, &path));
            open.extend(query::mask(&stage, &path));
            let number = number_of(&stage, &path, &fingerprint);
            let range = number.and_then(|n| ranges.get(&n));
            let known = range.and_then(|r| parts.get(&(r.start, r.end)));
            if let (Some(number), Some((part, before, after))) = (number, known) {
                let (before, after) = (before.clone(), after.clone());
                let own = Own {
                    part,
                    path,
                    before,
                    after,
                };
                objects.insert(number, own);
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

type Found<'p> = HashMap<(usize, usize), (&'p Part, Lines, Lines)>;

/// Every part by where it is in the data, with what holds before and after it.
fn follow<'p>(part: &'p Part, data: &[u8], state: &mut Lines, out: &mut Found<'p>) {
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
            state.line(line);
        }
    };
    say(part.all.start..inside.max(part.all.start), state);
    // (What it is made of is in comments: that says nothing about the others.)
    let mut own = before.clone();
    part.own.iter().for_each(|p| follow(p, data, &mut own, out));
    let masks = part.mask.iter().flat_map(|m| &m.parts);
    let mut own = Lines::default();
    masks.for_each(|p| follow(p, data, &mut own, out));
    for inner in &part.parts {
        follow(inner, data, state, out);
    }
    say(part.about.clone(), state);
    let key = (part.all.start, part.all.end);
    out.insert(key, (part, before, state.clone()));
}

// ---------------------------------------------------------------- the same or not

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
    /// The places of the texts, once one is moved. `None` in it: they are not read.
    texts: Option<Option<Engine>>,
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
            if self.now.get(slot, self.cmyk) != line {
                let line = line.to_owned();
                self.line(&line);
            }
        }
    }

    fn copy(&mut self, range: Range<usize>) {
        self.out.extend_from_slice(&self.data[range]);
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
            && inside.len() == before.len()
            && inside.iter().zip(&before).all(|(a, b)| {
                number(self.stage, a) == number(&self.was.stage, b) && self.same(a, b)
            })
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
            self.copy(own.part.all.clone());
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
        if is(&PrimType::ART_LAYER) {
            self.layer(art, &view, own, to);
        } else if is(&PrimType::ART_PATH) {
            self.path(&view, own, to);
        } else if is(&PrimType::ART_GROUP) && view.value("live:kind").is_none() {
            self.group(art, &view, own, to);
        } else {
            // What cannot be written anew stays as it was, if it was there.
            let what = match is(&PrimType::ART_TEXT) {
                true => LostKind::Text,
                false => LostKind::Placed,
            };
            self.lose(what, name(&view));
            if let Some(own) = own {
                let all: Vec<usize> = (0..SLOTS).collect();
                self.hold(&own.before, &all);
                self.copy(own.part.all.clone());
                self.now = own.after.clone();
            }
        }
    }

    /// Writes what is as it was but for its place. `false`: it is not, or that is not known.
    fn moved(&mut self, art: &PrimPath, own: &Own<'p>, to: Affine) -> bool {
        const PLACE: &[&str] = &[
            "transform:position",
            "transform:anchor_point",
            "transform:scale",
            "transform:rotation",
            "transform:skew",
        ];
        let was = place::in_drawing(&self.was.stage, &own.path);
        let is_layer = own.part.kind == PartKind::Layer;
        if is_layer || was.determinant().abs() < 1e-12 || !self.is_same(art, &own.path, PLACE) {
            return false;
        }
        let how = to * was.inverse();
        let by = Move::new(how, self.ruler);
        let Some((lines, texts)) = by.part(self.data, own.part) else {
            return false;
        };
        if !texts.is_empty() {
            let data = self.data;
            let engine = self.texts.get_or_insert_with(|| Engine::read(data));
            let Some(engine) = engine
                .as_mut()
                .filter(|e| texts.iter().all(|t| e.knows(*t)))
            else {
                return false;
            };
            for text in texts {
                let placed = engine.place(text, how);
                debug_assert!(placed.is_some(), "it knows them");
            }
        }
        // (Its pattern can be one that was said before it.)
        let mut before = own.before.clone();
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
        self.now = Lines::default();
        match begins {
            Some(range) => {
                self.copy(range.clone());
                self.follow(range);
            }
            None => {
                let on = |attr: &str, or: bool| u8::from(flag(view, attr, or));
                let color = view.value("color").and_then(Value::as_f64).unwrap_or(0.0) as i64;
                let [r, g, b] = super::write::LAYER_COLORS[color.rem_euclid(7) as usize];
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
        // One that was ungrouped is nothing itself.
        if flag(view, "dissolved", false) {
            return self.inside(art, to);
        }
        let inside = query::artwork(self.stage, art);
        if inside.is_empty() {
            return;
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
        let mask = query::mask(self.stage, art).is_some();
        let before = self.was.clone();
        let was = own.and_then(|o| Some((o, before.stage.prim(&o.path)?)));
        let about = was.filter(|(own, was)| {
            let kind = [PartKind::Group, PartKind::Clip].contains(&own.part.kind);
            let without = ["transform:position", "transform:anchor", "transform:scale"];
            let more = ["transform:rotation", "transform:skew", "visible", "locked"];
            let without = [&without[..], &more[..]].concat();
            let moved = !close(to, place::in_drawing(&before.stage, &own.path));
            kind && same_self(view, was, &without) && (own.part.mask.is_none() || !moved)
        });
        match about {
            Some((own, _)) => {
                self.copy(own.part.about.clone());
                self.follow(own.part.about.clone());
            }
            None => {
                if let Some(name) = name(view) {
                    let name = name.to_owned();
                    self.dictionary(&name);
                }
                if mask {
                    self.lose(LostKind::Mask, name(view));
                }
                self.seen(view, "6 () XW");
            }
        }
    }

    /// How a group or a layer is seen as a whole.
    fn seen(&mut self, view: &PrimView<'_>, end: &str) {
        let (isolated, knockout) = (
            flag(view, "isolated", false),
            view.value("knockout").and_then(Value::as_str) == Some("on"),
        );
        let (opacity, blend) = whole(view);
        if (opacity, blend, isolated, knockout) == (1.0, 0, false, false) {
            return self.line("9 () XW");
        }
        self.line(&format!(
            "{blend} {} {} {} 0 Xy",
            number(opacity),
            if isolated { 1 } else { 0 },
            if knockout { 1 } else { 2 },
        ));
        self.line("0 0 Xd");
        self.line(end);
    }

    fn dictionary(&mut self, name: &str) {
        let id = self.names.of(name);
        self.line("%_/ArtDictionary :");
        self.line(&format!("%_/XMLUID : ({id}) ; (AI10_ArtUID) ,"));
        self.line("%_;");
        self.line("%_");
    }

    /// Whether it is locked, and hidden.
    fn flags(&mut self, view: &PrimView<'_>) {
        let mut want = Lines::default();
        want.line(&format!("{} A", u8::from(flag(view, "locked", false))));
        want.line(&format!("{} Xw", u8::from(!flag(view, "visible", true))));
        self.hold(&want, &[0, 1]);
    }

    fn path(&mut self, view: &PrimView<'_>, own: Option<&Own<'p>>, to: Affine) {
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
            there && same_self(view, was, &["name", "visible", "locked"])
        });
        if let Some((own, _)) = same_look {
            let drawn = own.part.all.start..own.part.about.start;
            self.hold(&own.before, &(2..SLOTS).collect::<Vec<_>>());
            let text = String::from_utf8_lossy(&self.data[drawn]);
            let own_flags = |l: &&str| l.ends_with(" A") || l.ends_with(" Xw");
            let lines = text.split_terminator('\r').filter(|l| !own_flags(l));
            lines.for_each(|l| self.line(l));
            return self.about_path(view, was);
        }
        let (fill, stroke) = self.paint(view);
        let compound = contours.len() > 1;
        if compound {
            self.line("*u");
        }
        for contour in contours {
            self.line(&format!("{} As", contour.anchors.len()));
            self.contour(contour, to);
            let paint = match (clips, fill, stroke) {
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
        }
        if compound {
            self.line("*U");
        }
        self.about_path(view, was);
    }

    /// What is said about a path once it is drawn.
    fn about_path(&mut self, view: &PrimView<'_>, was: Option<(&Own<'p>, PrimView<'_>)>) {
        // (What a live shape says of its size is no longer so.)
        let same = was.filter(|(own, was)| name(was) == name(view) && !self.is_live(own.part));
        match same {
            Some((own, _)) => self.copy(own.part.about.clone()),
            None => {
                if let Some(name) = name(view) {
                    let name = name.to_owned();
                    self.dictionary(&name);
                }
            }
        }
    }

    fn is_live(&self, part: &Part) -> bool {
        let text = &self.data[part.about.clone()];
        text.windows(9).any(|w| w == b"LiveShape")
    }

    /// The fill and the stroke of a path. Which of them it has.
    fn paint(&mut self, view: &PrimView<'_>) -> (bool, bool) {
        let mut found: [Option<String>; 2] = [None, None];
        let mut more = false;
        let mut order = Vec::new();
        for item in look::items(view) {
            let kind = view.value(&look::attr(&item, "kind"));
            let kind = kind.and_then(Value::as_str).unwrap_or("none");
            if kind == "none" || !flag(view, &look::attr(&item, "visible"), true) {
                continue;
            }
            let which = usize::from(item.starts_with("stroke"));
            order.push(which);
            match &mut found[which] {
                slot @ None => *slot = Some(item),
                Some(_) => more = true,
            }
        }
        // (The stroke is over the fill.)
        if more || order.starts_with(&[0, 1]) {
            self.lose(LostKind::Look, name(view));
        }
        let mut want = self.now.clone();
        for (which, item) in found.iter().enumerate() {
            let Some(item) = item else { continue };
            let of = |what: &str| view.value(&look::attr(item, what));
            let on = |what: &str| u8::from(flag(view, &look::attr(item, what), false));
            want.line(&format!("{} {}", on("overprint"), ["O", "R"][which]));
            if of("kind").and_then(Value::as_str) != Some("color") {
                self.lose(LostKind::Paint, name(view));
            }
            let inks = match of("ink") {
                Some(Value::FloatList(v)) => <[f64; 4]>::try_from(v.as_slice()).ok(),
                _ => None,
            };
            let rgb = match of("color") {
                Some(Value::Color([r, g, b, _])) => [*r, *g, *b],
                _ => [0.5; 3],
            };
            let list = |v: &[f64]| v.iter().map(|v| number(*v)).collect::<Vec<_>>().join(" ");
            let line = match self.cmyk {
                true => {
                    let inks = inks.unwrap_or_else(|| plain_inks(rgb));
                    format!("{} {}", list(&inks), ["k", "K"][which])
                }
                false => format!("0 0 0 0 {} {}", list(&rgb), ["Xa", "XA"][which]),
            };
            want.line(&line);
        }
        let (opacity, blend) = whole(view);
        want.line(&format!("{blend} {} 0 0 0 Xy", number(opacity)));
        if let Some(item) = &found[1] {
            let of = |what: &str| view.value(&look::attr(item, what));
            let float = |what: &str, or: f64| of(what).and_then(Value::as_f64).unwrap_or(or);
            let one_of = |what: &str, all: [&str; 2]| {
                let is = of(what).and_then(Value::as_str);
                is.and_then(|is| all.iter().position(|a| *a == is))
                    .map_or(0, |i| i + 1)
            };
            let dashes = match of("dashes") {
                Some(Value::FloatList(v)) => v
                    .iter()
                    .take(6)
                    .map(|v| number(*v) + " ")
                    .collect::<String>(),
                _ => String::new(),
            };
            want.line(&format!(
                "{} J {} j {} w {} M [{dashes}]{} d",
                one_of("line_cap", ["round", "projecting"]),
                one_of("line_join", ["round", "bevel"]),
                number(float("width", 1.0)),
                number(float("miter_limit", 10.0)),
                number(float("dash_offset", 0.0)),
            ));
        }
        let even = found[0].as_ref().is_some_and(|item| {
            let rule = view.value(&look::attr(item, "fill_rule"));
            rule.and_then(Value::as_str) == Some("even_odd")
        });
        want.line(if even { "1 XR" } else { "0 XR" });
        self.hold(&want, &(2..SLOTS).collect::<Vec<_>>());
        (found[0].is_some(), found[1].is_some())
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

/// Inks for a color somebody gave an object of a CMYK drawing without any.
fn plain_inks(rgb: [f64; 3]) -> [f64; 4] {
    let black = 1.0 - rgb.iter().copied().fold(0.0, f64::max);
    if black >= 1.0 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let [c, m, y] = rgb.map(|v| (1.0 - v - black) / (1.0 - black));
    [c, m, y, black]
}

/// The kinds of what was lost, with how many there are of each.
pub fn count_lost(lost: &[Lost]) -> BTreeMap<LostKind, usize> {
    let mut out = BTreeMap::new();
    for one in lost {
        *out.entry(one.what).or_default() += 1;
    }
    out
}
