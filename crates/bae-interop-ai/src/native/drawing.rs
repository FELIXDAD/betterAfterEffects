//! An .ai file as a drawing of BAI has it: every object is one there, with its own numbers, where
//! [`super::Native`] says what the artwork looks like. What BAI has no object for is a group of
//! what that draws, marked `live:kind`.
//!
//! Every object says which one of the file it is (`ai:of`): the file's data are kept beside the
//! project, and what nobody changed is written back from there as it was ([`super::parts`]).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use bae_draw::commands::NewSwatch;
use bae_draw::effects::GAUSSIAN_BLUR;
use bae_draw::{
    ColorMode, DrawingOutput, NewArt, NewArtboard, NewEffect, NewKind, NewMask, build, place,
};
use bae_model::outline::{Anchor, Contour, Outline};
use bae_model::{CommandError, PrimPath, Stage, Transaction, Value};
use bae_vector::kurbo::{Affine, BezPath, Point, Rect, Shape as _, Vec2};
use bae_vector::{BlendMode, Gradient, GradientKind, LineCap, LineJoin};

use super::brushes;
use super::look::{self, Ink, Look, Setup};
use super::palette::{self, Palette, Swatches};
use super::parts::{self, MaskPart, Part, PartKind, Parts};
use super::save::symbols;
use super::style::Styles;
use super::text::Texts;
use super::{bare, image, mesh, plain_name, quoted};
use crate::doc::{AiImage, AiText};
use crate::import::blend_token;

/// An .ai file, read to be a drawing.
#[derive(Debug, Default)]
pub struct OpenedDrawing {
    pub cmyk: bool,
    pub artboards: Vec<NewArtboard>,
    /// Of its rulers. `None`, as the two below: it is not said.
    pub units: Option<String>,
    /// Left, top, right, bottom.
    pub bleed: Option<[f64; 4]>,
    /// Of its effects, pixels per inch.
    pub resolution: Option<f64>,
    /// The topmost first. Their pictures and symbols are at `picture_path` and `symbol_path`
    /// until they are in the project.
    pub layers: Vec<NewArt>,
    pub symbols: Vec<OpenedSymbol>,
    /// Their numbers in the order of the Symbols panel: those that others show come first there.
    pub symbol_order: Vec<usize>,
    pub patterns: Vec<OpenedPattern>,
    pub brushes: Vec<OpenedBrush>,
    /// The arrowheads its strokes have, with what they are called.
    pub arrows: Vec<(String, Vec<NewArt>)>,
    pub styles: Vec<OpenedStyle>,
    /// Those in no group first, then each color group.
    pub swatches: Vec<Swatches>,
    pub pictures: Vec<AiImage>,
    /// What Illustrator's data are known by.
    pub fingerprint: String,
    /// What of it BAI shows but cannot edit yet, or shows in another way.
    pub notes: Vec<Kept>,
}

#[derive(Debug)]
pub struct OpenedSymbol {
    pub name: String,
    pub dynamic: bool,
    pub objects: Vec<NewArt>,
}

#[derive(Debug)]
pub struct OpenedPattern {
    pub name: String,
    /// Of the piece that is repeated.
    pub size: [f64; 2],
    /// From its top left corner on.
    pub objects: Vec<NewArt>,
}

#[derive(Debug)]
pub struct OpenedBrush {
    pub name: String,
    /// The attributes of a `Brush`.
    pub set: BTreeMap<String, Value>,
    /// From the top left corner of its box on.
    pub objects: Vec<NewArt>,
}

/// A graphic style whose look BAI can do.
#[derive(Debug)]
pub struct OpenedStyle {
    pub name: String,
    /// It looks as this does.
    pub look: NewArt,
}

/// Something that is kept as it is in the file.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Kept {
    pub what: KeptKind,
    /// The object's name, if it has one.
    pub object: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum KeptKind {
    /// Effects, brushes, graphic styles: a look from the Appearance panel.
    Appearance,
    Blend,
    Envelope,
    LivePaint,
    /// Another plug-in's object.
    Plugin,
    Mesh,
    Pattern,
    Gradient,
    Picture,
    Text,
    Symbol,
}

/// Where the pictures and symbols of an [`OpenedDrawing`] are said to be before they are anywhere.
pub(crate) fn picture_path(number: usize) -> PrimPath {
    PrimPath::new(&format!("/ai_pictures/p{number}")).expect("a path")
}

pub(crate) fn pattern_path(number: usize) -> PrimPath {
    PrimPath::new(&format!("/ai_patterns/p{number}")).expect("a path")
}

/// The attribute of a graphic style that says how the file calls it.
pub(super) const STYLE_CALLED: &str = "ai:style";

fn style_path(number: usize) -> PrimPath {
    PrimPath::new(&format!("/ai_styles/s{number}")).expect("a path")
}

fn symbol_path(number: usize) -> PrimPath {
    PrimPath::new(&format!("/ai_symbols/s{number}")).expect("a path")
}

/// Reads `data`, Illustrator's own, unpacked. `Err`: why not.
pub(crate) fn open(data: Vec<u8>) -> Result<OpenedDrawing, &'static str> {
    let cut = parts::cut(&data).ok_or("its data are of another kind")?;
    Ok(read(&data, &cut, true).0)
}

/// Where each object is in the data, by the number `ai:of` has.
pub(super) type Ranges = HashMap<usize, Range<usize>>;

/// Reads `data`, cut into its objects. `pixels`: also those of its pictures.
pub(super) fn read(data: &[u8], cut: &Parts, pixels: bool) -> (OpenedDrawing, Ranges) {
    let mut reader = Reader::new(data, cut);
    reader.pixels = pixels;
    let mut out = OpenedDrawing::default();
    let mut said = super::setup::Said::default();
    for line in reader.head.split(['\r', '\n']) {
        if let Some(comment) = line.strip_prefix('%') {
            said.line(comment);
        }
    }
    out.artboards = said.artboards();
    (out.units, out.bleed, out.resolution) = (said.units(), said.bleed(), said.resolution());
    let mut state = State::default();
    reader.palette = Palette::read(palette::text(&reader.head), &reader.setup);
    reader.read_brushes();
    reader.read_styles();
    let layers = cut
        .layers
        .iter()
        .filter_map(|part| reader.object(part, &mut state));
    out.layers = layers.collect();
    out.layers.reverse();
    out.cmyk = reader.setup.is_cmyk();
    out.swatches = std::mem::take(&mut reader.palette.groups);
    // (What is not read of a pattern that nothing is painted with is nothing that is missing.)
    let notes = reader.notes.len();
    for swatch in out.swatches.iter_mut().flat_map(|g| &mut g.all) {
        if let Some(Value::String(name)) = swatch.set.get("pattern") {
            let pattern = reader.pattern(&name.clone());
            match pattern {
                Some((number, _)) => {
                    let of = Value::PrimRef(pattern_path(number));
                    swatch.set.insert("pattern".into(), of);
                }
                None => _ = swatch.set.remove("pattern"),
            }
        }
    }
    // (Nor of a symbol that nothing shows. Those that are shown are there already.)
    let head = &data[cut.head.clone()];
    // (Arrowheads are symbols, too, which no panel has.)
    let mut names = symbols::names(head);
    names.retain(|name| reader.arrows.iter().all(|(arrow, _)| arrow != name));
    for name in names {
        reader.symbol(&name);
        out.symbol_order
            .extend(reader.known.get(&name).copied().flatten());
    }
    for block in symbols::blocks(head).into_iter().filter(|b| b.dynamic) {
        if let Some(Some(number)) = reader.known.get(&block.name) {
            reader.symbols[*number].dynamic = true;
        }
    }
    reader.notes.truncate(notes);
    out.fingerprint = std::mem::take(&mut reader.fingerprint);
    (out.pictures, out.symbols) = (reader.pictures, reader.symbols);
    out.patterns = reader.patterns;
    out.arrows = reader.arrows;
    let styles = reader.graphic_styles.into_iter();
    out.styles = styles
        .map(|(name, look)| OpenedStyle { name, look })
        .collect();
    let brushes = reader.brushes.into_iter();
    out.brushes = brushes
        .map(|(said, objects)| OpenedBrush {
            name: said.name,
            set: said.set,
            objects,
        })
        .collect();
    out.notes = reader.notes;
    out.notes.sort_unstable();
    out.notes.dedup();
    (out, reader.ranges)
}

impl OpenedDrawing {
    /// Makes the drawing, as part of a command. `pictures`: where in the project
    /// [`OpenedDrawing::pictures`] are now.
    pub fn create(
        mut self,
        tx: &mut Transaction<'_>,
        name: Option<String>,
        parent: Option<PrimPath>,
        pictures: &[PrimPath],
    ) -> Result<DrawingOutput, CommandError> {
        if pictures.len() != self.pictures.len() {
            return Err(CommandError::Failed(
                "a picture has no place in the project".into(),
            ));
        }
        let new = build::NewDrawing {
            name,
            parent,
            artboards: std::mem::take(&mut self.artboards),
            color_mode: match self.cmyk {
                true => ColorMode::Cmyk,
                false => ColorMode::Rgb,
            },
            units: self.units.take(),
            bleed: self.bleed,
            resolution: self.resolution,
            // (Then it gets an empty one.)
            without_layer: !self.layers.is_empty(),
            ..Default::default()
        };
        let made = build::drawing(tx, new)?;
        if !self.fingerprint.is_empty() {
            let of = Value::String(self.fingerprint.clone());
            bae_model::making::set(tx, &made.path, "ai:of", of)?;
        }
        self.resources(tx, &made.path, pictures, true)?;
        build::artwork(tx, &made.layer, self.layers)?;
        Ok(made)
    }

    /// Makes in `drawing`, which is not that of this file, what the artwork refers to: what it can
    /// use then is in [`Self::layers`]. `finer`: how many times the pixels an inch of its effects.
    pub(crate) fn come_in(
        &mut self,
        tx: &mut Transaction<'_>,
        drawing: &PrimPath,
        pictures: &[PrimPath],
        finer: f64,
    ) -> Result<(), CommandError> {
        if pictures.len() != self.pictures.len() {
            return Err(CommandError::Failed(
                "a picture has no place in the project".into(),
            ));
        }
        self.each_art(&mut |art| {
            for blur in art.effects.iter_mut().filter(|e| e.effect == GAUSSIAN_BLUR) {
                blur.params.values_mut().for_each(|v| *v *= finer);
            }
        });
        // (There they are known by where they were in the file.)
        self.each_art(&mut |art| art.set.retain(|attr, _| !attr.starts_with("ai:")));
        self.resources(tx, drawing, pictures, false)?;
        self.each_art(&mut |art| art.set.retain(|attr, _| !attr.starts_with("ai:")));
        Ok(())
    }

    /// Every object in it, those of its symbols, patterns, brushes and styles, too.
    fn each_art(&mut self, then: &mut dyn FnMut(&mut NewArt)) {
        fn all(art: &mut NewArt, then: &mut dyn FnMut(&mut NewArt)) {
            then(art);
            if let NewKind::Group { objects } | NewKind::Layer { objects } = &mut art.kind {
                objects.iter_mut().for_each(|o| all(o, then));
            }
            let mask = art.mask.iter_mut().flat_map(|m| &mut m.objects);
            mask.for_each(|o| all(o, then));
        }
        let symbols = self.symbols.iter_mut().flat_map(|s| &mut s.objects);
        let patterns = self.patterns.iter_mut().flat_map(|p| &mut p.objects);
        let brushes = self.brushes.iter_mut().flat_map(|b| &mut b.objects);
        let styles = self.styles.iter_mut().map(|s| &mut s.look);
        let resources = symbols.chain(patterns).chain(brushes).chain(styles);
        for art in self.layers.iter_mut().chain(resources) {
            all(art, then);
        }
    }

    /// Where what the artwork refers to is said to be, with what that refers to in turn, and what
    /// its arrowheads are called.
    fn used(&self) -> (HashSet<PrimPath>, HashSet<String>) {
        fn of(art: &NewArt, paths: &mut Vec<PrimPath>, arrows: &mut HashSet<String>) {
            for (attr, value) in &art.set {
                match value {
                    Value::PrimRef(path) => paths.push(path.clone()),
                    Value::String(name) if attr.contains(":arrow_") => {
                        arrows.insert(name.clone());
                    }
                    _ => {}
                }
            }
            match &art.kind {
                NewKind::Image { source, .. } | NewKind::Instance { source, .. } => {
                    paths.push(source.clone());
                }
                NewKind::Group { objects } | NewKind::Layer { objects } => {
                    objects.iter().for_each(|o| of(o, paths, arrows));
                }
                _ => {}
            }
            let mask = art.mask.iter().flat_map(|m| &m.objects);
            mask.for_each(|o| of(o, paths, arrows));
        }
        let said = |set: &BTreeMap<String, Value>, paths: &mut Vec<PrimPath>| {
            let refs = set.values().filter_map(|v| match v {
                Value::PrimRef(path) => Some(path.clone()),
                _ => None,
            });
            paths.extend(refs);
        };
        let (mut found, mut arrows) = (HashSet::new(), HashSet::new());
        let mut next = Vec::new();
        for art in &self.layers {
            of(art, &mut next, &mut arrows);
        }
        let mut inside: HashMap<PrimPath, Vec<PrimPath>> = HashMap::new();
        for (i, symbol) in self.symbols.iter().enumerate() {
            let has = inside.entry(symbol_path(i)).or_default();
            symbol.objects.iter().for_each(|o| of(o, has, &mut arrows));
        }
        for (i, pattern) in self.patterns.iter().enumerate() {
            let has = inside.entry(pattern_path(i)).or_default();
            pattern.objects.iter().for_each(|o| of(o, has, &mut arrows));
        }
        for (i, brush) in self.brushes.iter().enumerate() {
            let has = inside.entry(brushes::brush_path(i)).or_default();
            brush.objects.iter().for_each(|o| of(o, has, &mut arrows));
            said(&brush.set, has);
        }
        for (i, style) in self.styles.iter().enumerate() {
            of(
                &style.look,
                inside.entry(style_path(i)).or_default(),
                &mut arrows,
            );
        }
        for (i, swatch) in self.swatches.iter().flat_map(|g| &g.all).enumerate() {
            said(
                &swatch.set,
                inside.entry(palette::swatch_path(i)).or_default(),
            );
        }
        while let Some(path) = next.pop() {
            if let Some(has) = inside.get(&path) {
                next.extend(has.iter().filter(|p| !found.contains(*p)).cloned());
            }
            found.insert(path);
        }
        (found, arrows)
    }

    /// Makes what its artwork refers to in `drawing`, and has the artwork say where that is now.
    /// `own`: that is the drawing of the file, which has the names the file has, and all of it; else
    /// only what is used.
    fn resources(
        &mut self,
        tx: &mut Transaction<'_>,
        drawing: &PrimPath,
        pictures: &[PrimPath],
        own: bool,
    ) -> Result<(), CommandError> {
        let called = |tx: &mut Transaction<'_>, path: &PrimPath, attr: &str, of: Value| match own {
            true => bae_model::making::set(tx, path, attr, of),
            false => Ok(()),
        };
        let (used, arrows) = if own { Default::default() } else { self.used() };
        let is_used = |path: PrimPath| own || used.contains(&path);
        // (Nobody refers to what is not made: something has to be in its place.)
        let nowhere = PrimPath::root;
        // (What they refer to is said once all of that is there.)
        let mut swatches = Vec::new();
        let mut refer = Vec::new();
        if !own {
            let all = std::mem::take(&mut self.swatches);
            for new in all.into_iter().flat_map(|g| g.all) {
                let number = swatches.len();
                if !is_used(palette::swatch_path(number)) {
                    swatches.push(nowhere());
                    continue;
                }
                swatches.push(match there(tx.stage(), drawing, &new) {
                    Some(path) => path,
                    None => {
                        let mut new = new;
                        for name in ["swatch", "pattern"] {
                            if let Some(Value::PrimRef(of)) = new.set.remove(name) {
                                refer.push((number, name, of));
                            }
                        }
                        build::swatches(tx, drawing, None, vec![new])?.remove(0)
                    }
                });
            }
        }
        for mut group in std::mem::take(&mut self.swatches) {
            for (i, swatch) in group.all.iter_mut().enumerate() {
                for name in ["swatch", "pattern"] {
                    if let Some(Value::PrimRef(of)) = swatch.set.remove(name) {
                        refer.push((swatches.len() + i, name, of));
                    }
                }
            }
            swatches.extend(build::swatches(tx, drawing, group.group, group.all)?);
        }
        for (name, objects) in std::mem::take(&mut self.arrows) {
            let known = || bae_draw::arrow::find(tx.stage(), drawing, &name).is_some();
            if own || arrows.contains(&name) && !known() {
                build::arrow(tx, drawing, name, objects)?;
            }
        }
        self.settle(pictures, [&[], &[], &[], &[], &swatches]);
        let mut brushes = Vec::with_capacity(self.brushes.len());
        for (i, brush) in std::mem::take(&mut self.brushes).into_iter().enumerate() {
            if !is_used(brushes::brush_path(i)) {
                brushes.push(nowhere());
                continue;
            }
            let OpenedBrush { name, set, objects } = brush;
            let of = Value::String(name.clone());
            let made = build::brush(tx, drawing, name, set, objects)?;
            called(tx, &made, brushes::CALLED, of)?;
            brushes.push(made);
        }
        self.settle(pictures, [&[], &[], &brushes, &[], &swatches]);
        let mut styles = Vec::with_capacity(self.styles.len());
        for (i, style) in std::mem::take(&mut self.styles).into_iter().enumerate() {
            if !is_used(style_path(i)) {
                styles.push(nowhere());
                continue;
            }
            let OpenedStyle { name, look } = style;
            let of = Value::String(name.clone());
            let made = build::style(tx, drawing, name, look.set, &look.effects)?;
            called(tx, &made, STYLE_CALLED, of)?;
            styles.push(made);
        }
        let mut patterns = Vec::with_capacity(self.patterns.len());
        for i in 0..self.patterns.len() {
            if !is_used(pattern_path(i)) {
                patterns.push(nowhere());
                continue;
            }
            self.settle(pictures, [&[], &patterns, &brushes, &styles, &swatches]);
            let pattern = &mut self.patterns[i];
            let (name, size) = (pattern.name.clone(), pattern.size);
            let objects = std::mem::take(&mut pattern.objects);
            patterns.push(build::pattern(tx, drawing, name, size, objects)?);
        }
        // (Those that others show come first.)
        let mut symbols = Vec::with_capacity(self.symbols.len());
        for i in 0..self.symbols.len() {
            if !is_used(symbol_path(i)) {
                symbols.push(nowhere());
                continue;
            }
            let there = [&symbols[..], &patterns, &brushes, &styles, &swatches];
            self.settle(pictures, there);
            let symbol = &mut self.symbols[i];
            let (name, objects) = (symbol.name.clone(), std::mem::take(&mut symbol.objects));
            let of = Value::String(name.clone());
            let made = build::symbol(tx, drawing, name, objects)?;
            called(tx, &made, symbols::CALLED, of)?;
            if self.symbols[i].dynamic {
                bae_model::making::set(tx, &made, "dynamic", Value::Bool(true))?;
            }
            symbols.push(made);
        }
        // (As their panel has them.)
        if own && !self.symbol_order.is_sorted() {
            for number in &self.symbol_order {
                let path = &symbols[*number];
                let last = symbols.len().checked_sub(1);
                bae_model::commands::move_everywhere(tx, path, path, last)?;
            }
        }
        let there = [&symbols[..], &patterns, &brushes, &styles, &swatches];
        self.settle(pictures, there);
        for (number, name, of) in refer {
            let known = [
                places(&patterns, pattern_path),
                places(&swatches, palette::swatch_path),
            ];
            let to = known.into_iter().flatten().find(|(from, _)| *from == of);
            if let Some((_, to)) = to {
                bae_model::making::set(tx, &swatches[number], name, Value::PrimRef(to))?;
            }
        }
        Ok(())
    }

    /// Puts the pictures and symbols where they are now, and what is painted with.
    fn settle(
        &mut self,
        pictures: &[PrimPath],
        [symbols, patterns, brushes, styles, swatches]: [&[PrimPath]; 5],
    ) {
        let mut all: HashMap<PrimPath, PrimPath> = HashMap::new();
        all.extend(places(pictures, picture_path));
        all.extend(places(symbols, symbol_path));
        all.extend(places(patterns, pattern_path));
        all.extend(places(brushes, brushes::brush_path));
        all.extend(places(styles, style_path));
        all.extend(places(swatches, palette::swatch_path));
        let symbols = self.symbols.iter_mut().flat_map(|s| &mut s.objects);
        let patterns = self.patterns.iter_mut().flat_map(|p| &mut p.objects);
        let brushes = self.brushes.iter_mut().flat_map(|b| &mut b.objects);
        let styles = self.styles.iter_mut().map(|s| &mut s.look);
        let resources = symbols.chain(patterns).chain(brushes).chain(styles);
        for art in self.layers.iter_mut().chain(resources) {
            settle(art, &all);
        }
    }
}

/// The swatch of `drawing` that is as `new`: of one name and one color.
fn there(stage: &Stage, drawing: &PrimPath, new: &NewSwatch) -> Option<PrimPath> {
    let name = new.name.as_deref()?;
    let (color, ink) = (new.set.get("color")?, new.set.get("ink"));
    let kind = new.set.get("swatch_kind").and_then(Value::as_str);
    let global = kind == Some("spot") || new.set.get("global") == Some(&Value::Bool(true));
    let plain = matches!(kind, None | Some("process" | "spot")) && !new.set.contains_key("swatch");
    let same = |path: &PrimPath| {
        let view = stage.prim(path);
        view.is_some_and(|view| {
            view.display_name() == name
                && bae_draw::swatches::is_global(&view) == global
                && (view.value("color"), view.value("ink")) == (Some(color), ink)
        })
    };
    if !plain {
        return None;
    }
    let mut all = bae_draw::swatches::all(stage, drawing).into_iter();
    all.find(same)
}

/// Where each was said to be, and where it is.
fn places(all: &[PrimPath], at: fn(usize) -> PrimPath) -> Vec<(PrimPath, PrimPath)> {
    let all = all.iter().enumerate();
    all.map(|(i, path)| (at(i), path.clone())).collect()
}

fn settle(art: &mut NewArt, all: &HashMap<PrimPath, PrimPath>) {
    for value in art.set.values_mut() {
        if let Value::PrimRef(path) = value
            && let Some(now) = all.get(path)
        {
            path.clone_from(now);
        }
    }
    match &mut art.kind {
        NewKind::Image { source, .. } | NewKind::Instance { source, .. } => {
            if let Some(path) = all.get(source) {
                source.clone_from(path);
                // (Whether it still shows what it did there.)
                let source = Value::String(source.to_string());
                art.set.insert("ai:source".into(), source);
            }
        }
        NewKind::Group { objects } | NewKind::Layer { objects } => {
            objects.iter_mut().for_each(|o| settle(o, all));
        }
        _ => {}
    }
    let mask = art.mask.iter_mut().flat_map(|m| &mut m.objects);
    mask.for_each(|o| settle(o, all));
}

// ---------------------------------------------------------------- reading

/// What the lines before an object say about it.
#[derive(Clone, Debug, Default)]
struct State {
    look: Look,
    locked: bool,
    /// Of the fill and of the stroke.
    overprint: [bool; 2],
}

struct Reader<'d> {
    data: &'d [u8],
    head: String,
    setup: Setup,
    texts: Option<Texts>,
    /// The looks of the Appearance panel, once one is asked for.
    styles: Option<Rc<Styles>>,
    fingerprint: String,
    /// Of the objects, in the order they are in.
    count: usize,
    ranges: Ranges,
    pictures: Vec<AiImage>,
    /// They are read with their pixels.
    pixels: bool,
    symbols: Vec<OpenedSymbol>,
    /// Their numbers among those, by name.
    known: HashMap<String, Option<usize>>,
    patterns: Vec<OpenedPattern>,
    /// Their numbers, and where the top left corner of the piece is on the page of each.
    known_patterns: HashMap<String, Option<(usize, Vec2)>>,
    palette: Palette,
    /// With the artwork of those that have some.
    brushes: Vec<(brushes::Said, Vec<NewArt>)>,
    /// The arrowheads that something has.
    arrows: Vec<(String, Vec<NewArt>)>,
    /// Those of the panel that are known, and what looks so.
    graphic_styles: Vec<(String, NewArt)>,
    /// A symbol or a pattern is being read: that is not in the drawing itself.
    apart: bool,
    /// Where the origin of the paths of a symbol is on the canvas, while one is read.
    ruler: Option<Vec2>,
    /// From the numbers of what is read (y down) to where it goes.
    to: Affine,
    notes: Vec<Kept>,
}

/// What the data say before the first layer: colors and gradients.
pub(super) fn setup_of(head: &str) -> Setup {
    let mut setup = Setup::default();
    for line in head.split(['\r', '\n']).map(str::trim_end) {
        match line.strip_prefix('%') {
            Some(comment) => setup.comment(comment),
            None => {
                let (args, op) = line.rsplit_once(' ').unwrap_or(("", line));
                setup.line(args, op);
            }
        }
    }
    setup
}

impl<'d> Reader<'d> {
    fn new(data: &'d [u8], cut: &Parts) -> Self {
        // (Pictures in brushes and symbols are no text.)
        let (head, _) = image::split(&data[cut.head.clone()]);
        let mut setup = setup_of(&head);
        setup.read_profile(&head);
        let fingerprint = format!("{:x}", md5::compute(data));
        Reader {
            data,
            ruler: look::ruler(&head),
            head,
            setup,
            texts: None,
            styles: None,
            fingerprint: fingerprint[..16].to_owned(),
            count: 0,
            ranges: Ranges::new(),
            pictures: Vec::new(),
            pixels: true,
            symbols: Vec::new(),
            known: HashMap::new(),
            patterns: Vec::new(),
            known_patterns: HashMap::new(),
            palette: Palette::default(),
            brushes: Vec::new(),
            arrows: Vec::new(),
            graphic_styles: Vec::new(),
            apart: false,
            to: Affine::IDENTITY,
            notes: Vec::new(),
        }
    }

    /// The lines of a piece of the data, without the marks of comments.
    fn lines(&self, range: Range<usize>) -> Vec<String> {
        let (text, _) = image::split(&self.data[range]);
        let lines = text.split(['\r', '\n']);
        lines.map(|l| bare(l.trim_end()).to_owned()).collect()
    }

    fn note(&mut self, what: KeptKind, name: Option<&String>) {
        self.notes.push(Kept {
            what,
            object: name.cloned(),
        });
    }

    fn object(&mut self, part: &Part, state: &mut State) -> Option<NewArt> {
        let number = self.count;
        self.count += usize::from(!part.paired);
        let mut art = match part.kind {
            PartKind::Layer => self.layer(part, state),
            PartKind::Path | PartKind::Compound => self.path(part, state),
            PartKind::Group | PartKind::Clip => self.group(part, state),
            PartKind::Text => self.text(part, state),
            PartKind::Raster | PartKind::Placed | PartKind::Mesh => self.picture(part, state),
            PartKind::Symbol => self.instance(part, state),
            PartKind::Styled | PartKind::Plugin => self.drawn(part, state),
        }?;
        if !self.apart {
            // (What a symbol shows is written with the symbol.)
            self.ranges.insert(number, part.all.clone());
            let of = format!("{}:{number}", self.fingerprint);
            art.set.insert("ai:of".into(), Value::String(of));
        }
        if let Some(mask) = part.mask.as_deref().filter(|m| !m.disabled) {
            art.mask = self.mask(mask, state, &art);
        }
        Some(art)
    }

    /// The state the lines of `range` leave, and what they say of the look of the whole: its
    /// opacity and blending, if they do.
    fn follow(&self, range: Range<usize>, state: &mut State) {
        for line in self.lines(range) {
            let (args, op) = line.rsplit_once(' ').unwrap_or(("", &line));
            state.line(args, op, &self.setup);
        }
    }

    fn name(&self, part: &Part) -> Option<String> {
        // (Not that of something drawn in its dictionary: a mask.)
        let mut deep = 0;
        for line in self.lines(part.about.clone()) {
            match line.as_str() {
                "X=" => deep += 1,
                "X+" => deep -= 1,
                _ if deep > 0 => {}
                line => {
                    let id = line
                        .strip_prefix("/XMLUID : (")
                        .and_then(|l| l.split_once(") ;"));
                    if let Some((id, _)) = id {
                        return plain_name(id);
                    }
                }
            }
        }
        None
    }

    /// Those in `parts`, the topmost first.
    fn objects(&mut self, parts: &[Part], state: &mut State) -> Vec<NewArt> {
        let all = parts.iter().filter_map(|p| self.object(p, state));
        let mut all: Vec<NewArt> = all.collect();
        all.reverse();
        all
    }

    fn layer(&mut self, part: &Part, state: &mut State) -> Option<NewArt> {
        *state = State {
            look: self.look(),
            ..State::default()
        };
        let mut set = BTreeMap::new();
        let mut name = None;
        for line in self.lines(part.all.start..part.inside.start) {
            if let Some(args) = line.strip_suffix(" Lb") {
                let n: Vec<f64> = look::numbers(args).collect();
                let on = |i: usize| n.get(i).is_none_or(|v| *v != 0.0);
                let mut is = |attr: &str, value: bool, usual: bool| {
                    if value != usual {
                        set.insert(attr.to_owned(), Value::Bool(value));
                    }
                };
                is("visible", on(0), true);
                is("outline", !on(1), false);
                is("locked", !on(2), false);
                is("print", on(3), true);
                if let Some(color) = n.get(7) {
                    set.insert("color".into(), Value::Int(*color as i64));
                }
                if let (true, Some(dim)) = (n.get(4) == Some(&1.0), n.get(12)) {
                    set.insert("dim".into(), Value::Float(dim.clamp(0.0, 100.0)));
                }
            } else if let Some(args) = line.strip_suffix(" Ln") {
                name = quoted(args);
            }
        }
        let objects = self.objects(&part.parts, state);
        if self.is_seen_as_a_whole(part) {
            self.follow(part.about.clone(), state);
            set.extend(seen(&state.look));
        }
        Some(NewArt {
            kind: NewKind::Layer { objects },
            name: name.or_else(|| Some("Layer".into())),
            set,
            mask: None,
            effects: Vec::new(),
        })
    }

    /// How the next object looks if nothing says so.
    fn look(&self) -> Look {
        match self.apart {
            false => Look::default(),
            true => Look::on_canvas(self.ruler),
        }
    }

    /// Whether what is said about it ends with how it is seen as a whole: `6 () XW`.
    fn is_seen_as_a_whole(&self, part: &Part) -> bool {
        let lines = self.lines(part.about.clone());
        let whole = lines.iter().rev().find(|l| l.ends_with(" XW"));
        whole.is_some_and(|l| l.starts_with(['6', '7']))
    }

    /// `None`: there is nothing in it.
    fn group(&mut self, part: &Part, state: &mut State) -> Option<NewArt> {
        self.follow(part.all.start..part.inside.start, state);
        let mut set = flags(state);
        let mut objects = self.objects(&part.parts, state);
        // (Its clipping path is the last of them in the data.)
        let clipping = |o: &NewArt| o.set.contains_key("clips");
        if part.kind == PartKind::Clip && !objects.iter().any(clipping) {
            objects
                .first_mut()
                .map(|o| o.set.insert("clips".into(), Value::Bool(true)));
        }
        if self.is_seen_as_a_whole(part) {
            self.follow(part.about.clone(), state);
            set.extend(seen(&state.look));
            if state.look.isolated {
                set.insert("isolated".into(), Value::Bool(true));
            }
            if state.look.knockout {
                set.insert("knockout".into(), Value::Enum("on".into()));
            }
        }
        (!objects.is_empty()).then(|| NewArt {
            kind: NewKind::Group { objects },
            name: self.name(part),
            set,
            mask: None,
            effects: Vec::new(),
        })
    }

    /// A path or a compound path.
    fn path(&mut self, part: &Part, state: &mut State) -> Option<NewArt> {
        let mut drawn = Drawn::default();
        self.outline(part, state, &mut drawn);
        let Drawn {
            mut outline,
            op,
            clips,
            guide,
            state: painted,
        } = drawn;
        let state = &painted.unwrap_or_else(|| state.clone());
        outline.contours.retain(|c| !c.anchors.is_empty());
        if outline.is_empty() {
            return None;
        }
        let name = self.name(part);
        let mut set = flags(state);
        set.extend(seen(&state.look));
        let middle = place::bez_path(&outline).bounding_box().center();
        if guide {
            set.insert("guide".into(), Value::Bool(true));
        } else {
            self.paint(&mut set, state, &op, middle, name.as_ref());
        }
        if clips {
            set.insert("clips".into(), Value::Bool(true));
        }
        Some(NewArt {
            kind: NewKind::Path { outline },
            name,
            set,
            mask: None,
            effects: Vec::new(),
        })
    }

    fn outline(&self, part: &Part, state: &mut State, out: &mut Drawn) {
        if !part.parts.is_empty() {
            // (Letters made outlines are in a group each in there.)
            self.follow(part.all.start..part.inside.start, state);
            part.parts.iter().for_each(|p| self.outline(p, state, out));
            return;
        }
        let mut contour = Contour::default();
        let place = |x: f64, y: f64| {
            let at = self.to * Point::new(x, -y);
            [at.x, at.y]
        };
        for line in self.lines(part.all.start..part.about.start) {
            let (args, op) = line.rsplit_once(' ').unwrap_or(("", &line));
            match op {
                "m" | "L" | "l" | "C" | "c" | "V" | "v" | "Y" | "y" => {
                    let n: Vec<f64> = look::numbers(args).collect();
                    point(&mut contour, op, &n, &place);
                }
                "W" | "W*" => out.clips = true,
                "f" | "F" | "s" | "S" | "b" | "B" | "n" | "N" | "*" => {
                    out.guide = op == "*";
                    let closed = op.as_bytes()[0].is_ascii_lowercase() || args.contains("(n)");
                    out.op = op.to_owned();
                    // (A gradient ends after the path.)
                    out.state = Some(state.clone());
                    end(&mut contour, closed);
                    out.outline.contours.push(std::mem::take(&mut contour));
                }
                _ => state.line(args, op, &self.setup),
            }
        }
    }

    /// How a path is painted that ends with `op`; `middle`: where its own origin is.
    fn paint(
        &mut self,
        set: &mut BTreeMap<String, Value>,
        state: &State,
        op: &str,
        middle: Point,
        name: Option<&String>,
    ) {
        let look = &state.look;
        let patterns = look.patterns(op).map(|named| {
            named.map(|named| {
                let named = named?;
                let (number, corner) = self.pattern(&named.name)?;
                let to = Affine::translate(-middle.to_vec2()) * self.to * look.canvas_to_paths();
                Some((number, to * named.to_page * Affine::translate(corner)))
            })
        });
        for (stroke, item, inks) in [(false, "fill", look.fill), (true, "stroke", look.stroke)] {
            let painted = match stroke {
                false => matches!(op, "f" | "F" | "b" | "B"),
                true => matches!(op, "s" | "S" | "b" | "B"),
            };
            if !painted {
                continue;
            }
            let mut put = |what: &str, value: Value| {
                set.insert(format!("{item}:{what}"), value);
            };
            let gradient = look.gradient(stroke, &self.setup);
            let pattern = patterns[usize::from(!stroke)];
            let kind = match &gradient {
                Some(Some((gradient, ramp))) => {
                    let to = Affine::translate(-middle.to_vec2()) * self.to;
                    self::gradient(gradient, to, &mut put);
                    for (what, value) in ramp.values(&self.setup) {
                        put(what, value);
                    }
                    "gradient"
                }
                Some(None) => {
                    put("color", Value::Color([0.5, 0.5, 0.5, 1.0]));
                    "color"
                }
                // (Grey, where it is not known.)
                None if let Some(pattern) = pattern => {
                    put("color", Value::Color([0.5, 0.5, 0.5, 1.0]));
                    if let Some((number, at)) = pattern {
                        put("pattern", Value::PrimRef(pattern_path(number)));
                        put("pattern_at", Value::FloatList(at.as_coeffs().to_vec()));
                    }
                    "pattern"
                }
                None => {
                    // A color of the document that has a name: all of it, and how much of that.
                    let named = look.named[usize::from(stroke)].as_ref();
                    let swatch = named.and_then(|s| Some((s, self.palette.known.get(&s.name)?)));
                    let ink = match swatch {
                        Some((said, _)) => said.ink,
                        None => inks.unwrap_or(Ink::Rgb([0.0; 3])),
                    };
                    let [r, g, b] = self.setup.rgb(ink);
                    put("color", Value::Color([r, g, b, 1.0]));
                    if let Some((said, number)) = swatch {
                        put("swatch", Value::PrimRef(palette::swatch_path(*number)));
                        if said.tint < 100.0 {
                            put("tint", Value::Float(said.tint));
                        }
                    }
                    if let (Ink::Cmyk(inks), true) = (ink, self.setup.is_cmyk()) {
                        put("ink", Value::FloatList(inks.to_vec()));
                    }
                    if swatch.is_some() { "swatch" } else { "color" }
                }
            };
            put("kind", Value::Enum(kind.into()));
            if state.overprint[usize::from(stroke)] {
                put("overprint", Value::Bool(true));
            }
            if !stroke && look.even_odd {
                put("fill_rule", Value::Enum("even_odd".into()));
            }
            if stroke {
                stroke_style(&look.style, &mut put);
            }
            if matches!(gradient, Some(None)) {
                self.note(KeptKind::Gradient, name);
            } else if pattern == Some(None) {
                self.note(KeptKind::Pattern, name);
            }
        }
    }

    fn text(&mut self, part: &Part, state: &mut State) -> Option<NewArt> {
        let lines = self.lines(part.all.start..part.about.start);
        let mut block = lines.split(|l| l == "/AI11Text :");
        for line in block.next().unwrap_or_default() {
            let (args, op) = line.rsplit_once(' ').unwrap_or(("", line));
            state.line(args, op, &self.setup);
        }
        let hidden = flags(state);
        let block: Vec<&str> = block
            .next()
            .unwrap_or_default()
            .iter()
            .map(String::as_str)
            .collect();
        for line in &block {
            let (args, op) = line.rsplit_once(' ').unwrap_or(("", line));
            if !line.starts_with(['%', '/']) && !op.starts_with(',') {
                state.line(args, op, &self.setup);
            }
        }
        let texts = (self.texts).get_or_insert_with(|| Texts::read(&self.head, &self.setup));
        let read = texts.of(block.into_iter());
        let name = self.name(part);
        let mut set = hidden;
        if self.is_seen_as_a_whole(part) {
            self.follow(part.about.clone(), state);
            set.extend(seen(&state.look));
        }
        let Ok((text, unlike)) = read else {
            self.note(KeptKind::Text, name.as_ref());
            return Some(self.nothing(name, set));
        };
        // (In a shape it runs as in Illustrator.)
        if unlike.iter().any(|u| *u != crate::Difference::TextShape) {
            self.note(KeptKind::Text, name.as_ref());
        }
        // (The texts of symbols and patterns are about an origin of their own, too: that of the
        // canvas, and down as here.)
        let to = match (self.apart, self.ruler) {
            (true, Some(ruler)) if self.to == look::UP => Affine::translate(ruler),
            (true, Some(ruler)) => self.to * Affine::translate(ruler),
            _ => self.to,
        };
        let kind = text_art(&text, to, &mut set);
        Some(NewArt {
            kind,
            name,
            set,
            mask: None,
            effects: Vec::new(),
        })
    }

    /// A picture, or a gradient mesh as one.
    fn picture(&mut self, part: &Part, state: &mut State) -> Option<NewArt> {
        let (text, pixels) = image::split(&self.data[part.all.clone()]);
        let lines: Vec<&str> = text
            .split(['\r', '\n'])
            .map(|l| bare(l.trim_end()))
            .collect();
        let begins = |l: &&str| {
            l.starts_with("%AI5_BeginRaster") || *l == "%AI5_BeginPlace" || *l == "/Mesh X!"
        };
        let at = lines.iter().position(begins)?;
        for line in &lines[..at] {
            let (args, op) = line.rsplit_once(' ').unwrap_or(("", line));
            state.line(args, op, &self.setup);
        }
        let ends = |l: &&&str| !l.starts_with("%AI5_End") && **l != "/End X!";
        let block = lines[at + 1..].iter().take_while(ends).copied();
        let read = match part.kind {
            PartKind::Raster => {
                let pixels = pixels.first().copied().unwrap_or_default();
                image::embedded(block, pixels, &self.setup).map(|(mut image, raw)| {
                    let pixels = || Arc::new(image::decoded(&raw, &self.setup));
                    image.pixels = self.pixels.then(pixels);
                    image
                })
            }
            PartKind::Placed => image::linked(block),
            _ => mesh::image(block, &self.setup),
        };
        let mut set = flags(state);
        // (An embedded one has it before it, as a path does.)
        if part.kind == PartKind::Raster {
            set.extend(seen(&state.look));
        }
        let name = self.name(part);
        if self.is_seen_as_a_whole(part) {
            self.follow(part.about.clone(), state);
            set.extend(seen(&state.look));
        }
        let Some(image) = read else {
            self.note(KeptKind::Picture, name.as_ref());
            return Some(self.nothing(name, set));
        };
        if part.kind == PartKind::Mesh {
            self.note(KeptKind::Mesh, name.as_ref());
        }
        let own = self.to * state.look.canvas_to_paths() * image.to_board;
        let at = own * Point::ZERO;
        set.extend(transform(own));
        let name = name.or_else(|| image.name.clone());
        self.pictures.push(image);
        Some(NewArt {
            kind: NewKind::Image {
                source: picture_path(self.pictures.len() - 1),
                at: [at.x, at.y],
            },
            name,
            set,
            mask: None,
            effects: Vec::new(),
        })
    }

    fn instance(&mut self, part: &Part, state: &mut State) -> Option<NewArt> {
        let lines = self.lines(part.all.start..part.about.start);
        let mut shown = None;
        let mut place = None;
        let mut before = true;
        for line in &lines {
            before &= line != "/SymbolInstance :";
            if let Some(name) = line.strip_suffix(" /SymbolRef ,") {
                shown = quoted(name);
            } else if let Some(m) = line.strip_suffix(" /RTransformMatrix") {
                place = look::list(m).map(image::to_page);
            } else if before {
                let (args, op) = line.rsplit_once(' ').unwrap_or(("", line));
                state.line(args, op, &self.setup);
            }
        }
        let mut set = flags(state);
        let name = self.name(part);
        if self.is_seen_as_a_whole(part) {
            self.follow(part.about.clone(), state);
            set.extend(seen(&state.look));
        }
        let symbol = shown.and_then(|shown| self.symbol(&shown));
        let Some((symbol, place)) = symbol.zip(place) else {
            self.note(KeptKind::Symbol, name.as_ref());
            return Some(self.nothing(name, set));
        };
        // (A symbol's own numbers go up; here it is upright.)
        let own = self.to * state.look.canvas_to_paths() * place * look::UP;
        let at = own * Point::ZERO;
        set.extend(transform(own));
        Some(NewArt {
            kind: NewKind::Instance {
                source: symbol_path(symbol),
                at: [at.x, at.y],
            },
            name,
            set,
            mask: None,
            effects: Vec::new(),
        })
    }

    /// The number of the symbol `name`, which is read when it is first used.
    fn symbol(&mut self, name: &str) -> Option<usize> {
        if let Some(known) = self.known.get(name) {
            return *known;
        }
        // (One that shows itself shows nothing there.)
        self.known.insert(name.to_owned(), None);
        let parts = parts::symbol(self.data, name)?;
        let objects = self.apart(&parts, look::UP);
        self.symbols.push(OpenedSymbol {
            name: name.to_owned(),
            dynamic: false,
            objects,
        });
        let number = self.symbols.len() - 1;
        self.known.insert(name.to_owned(), Some(number));
        Some(number)
    }

    /// What is kept beside the drawing: `to` is from its numbers (y down) to where it goes.
    fn apart(&mut self, parts: &[Part], to: Affine) -> Vec<NewArt> {
        let before = std::mem::replace(&mut self.to, to);
        let apart = std::mem::replace(&mut self.apart, true);
        let count = self.count;
        let mut state = State {
            look: self.look(),
            ..State::default()
        };
        let mut objects = self.objects(parts, &mut state);
        (self.to, self.count, self.apart) = (before, count, apart);
        // (All of it is one group.)
        if let [
            NewArt {
                kind: NewKind::Group { objects: inside },
                set,
                mask: None,
                ..
            },
        ] = objects.as_mut_slice()
            && set.is_empty()
        {
            objects = std::mem::take(inside);
        }
        objects
    }

    /// The brushes, with their artwork from the corner of its box on. One whose artwork cannot be
    /// read draws nothing.
    fn read_brushes(&mut self) {
        for mut said in brushes::read(&self.head) {
            let mut objects = Vec::new();
            if let Some(name) = said.artwork.as_deref().filter(|_| said.settings.is_some()) {
                let notes = self.notes.len();
                let parts = parts::brush(self.data, name);
                objects = parts.map_or(Vec::new(), |parts| self.apart(&parts, look::UP));
                self.notes.truncate(notes);
                let area = frame(&objects).or_else(|| covered(&objects));
                let area = area.filter(|a| a.width() > 0.0 && a.height() > 0.0);
                match area {
                    Some(area) => {
                        let by = -area.origin().to_vec2();
                        objects.iter_mut().for_each(|o| moved(o, by));
                        let size = Value::Vec2([area.width(), area.height()]);
                        said.set.insert("size".into(), size);
                    }
                    None => (said.settings, objects) = (None, Vec::new()),
                }
            }
            let tiles = std::mem::take(&mut said.tiles);
            for (which, name) in tiles.iter().filter(|_| said.settings.is_some()) {
                objects.extend(self.tile(which, name));
            }
            // (One of its tiles cannot be read: it would be another brush.)
            if said.settings.is_some() && objects.len() < tiles.len() {
                (said.settings, objects) = (None, Vec::new());
            }
            self.brushes.push((said, objects));
        }
    }

    /// A tile of a pattern brush, with the left top corner of its box at the origin.
    fn tile(&mut self, which: &str, name: &str) -> Option<NewArt> {
        let notes = self.notes.len();
        let parts = parts::brush(self.data, name)?;
        let mut objects = self.apart(&parts, look::UP);
        self.notes.truncate(notes);
        let area = frame(&objects).or_else(|| covered(&objects));
        let area = area.filter(|a| a.width() > 0.0 && a.height() > 0.0)?;
        let by = -area.origin().to_vec2();
        objects.iter_mut().for_each(|o| moved(o, by));
        let set = [
            ("brush:tile", Value::Enum(which.to_owned())),
            ("brush:size", Value::Vec2([area.width(), area.height()])),
        ];
        Some(NewArt {
            kind: NewKind::Group { objects },
            name: None,
            set: set.map(|(k, v)| (k.to_owned(), v)).into(),
            mask: None,
            effects: Vec::new(),
        })
    }

    /// Reads the arrowhead `name`, a symbol that is in no panel. `None`: it cannot be read.
    fn arrow(&mut self, name: &str) -> Option<()> {
        if self.arrows.iter().any(|(own, _)| own == name) {
            return Some(());
        }
        let parts = parts::symbol(self.data, name)?;
        let notes = self.notes.len();
        let objects = self.apart(&parts, look::UP);
        self.notes.truncate(notes);
        self.arrows.push((name.to_owned(), objects));
        Some(())
    }

    /// The looks of the document.
    fn looks(&mut self) -> Rc<Styles> {
        let styles = self.styles.take();
        let styles = styles.unwrap_or_else(|| Rc::new(Styles::of(&self.head, &self.setup)));
        self.styles = Some(styles.clone());
        styles
    }

    /// The graphic styles whose look BAI can do. (Where a gradient lies that is on nothing, nobody
    /// says.)
    fn read_styles(&mut self) {
        let styles = self.looks();
        for name in styles.named() {
            let Some(look) = styles.painted(&name, &self.setup) else {
                continue;
            };
            let mut art = empty();
            if !look.items.is_empty() {
                let Some((set, order)) = self.look_set(&look.items, Point::ZERO, None) else {
                    continue;
                };
                art.set = set;
                art.set.extend(order_of(&order));
                art.effects = of_items(&look.items, &order);
            }
            let mut whole = Look::default();
            (whole.opacity, whole.blend) = look.whole;
            art.set.extend(seen(&whole));
            let [isolated, knockout] = look.apart;
            if isolated {
                art.set.insert("isolated".into(), Value::Bool(true));
            }
            if knockout {
                art.set.insert("knockout".into(), Value::Enum("on".into()));
            }
            art.effects.extend(look.effects);
            self.graphic_styles.push((name, art));
        }
    }

    /// The graphic style that a look with this name is.
    fn graphic_style(&self, name: &str) -> Option<Value> {
        let all = &self.graphic_styles;
        let number = all.iter().position(|(own, _)| own == name)?;
        Some(Value::PrimRef(style_path(number)))
    }

    /// The number of the pattern `name`, and the corner of its piece.
    fn pattern(&mut self, name: &str) -> Option<(usize, Vec2)> {
        if let Some(known) = self.known_patterns.get(name) {
            return *known;
        }
        self.known_patterns.insert(name.to_owned(), None);
        let ([x0, y0, x1, y1], parts) = parts::pattern(self.data, name)?;
        let corner = Vec2::new(x0, -y1);
        let notes = self.notes.len();
        let objects = self.apart(&parts, Affine::translate(-corner));
        self.notes.truncate(notes);
        self.patterns.push(OpenedPattern {
            name: name.to_owned(),
            size: [x1 - x0, y1 - y0],
            objects,
        });
        let known = (self.patterns.len() - 1, corner);
        self.known_patterns.insert(name.to_owned(), Some(known));
        Some(known)
    }

    /// An object that BAI has no kind for: what it draws, and what it is made of is kept.
    fn drawn(&mut self, part: &Part, state: &mut State) -> Option<NewArt> {
        let after = part.parts.last().map_or(part.all.start, |p| p.all.end);
        // (What it is made of has the first numbers.)
        let count = self.count;
        self.count += part.own.iter().map(number_of).sum::<usize>();
        // (What it draws with is said of the object, once.)
        let notes = self.notes.len();
        let pictures = self.pictures.len();
        let mut objects = self.objects(&part.parts, state);
        self.notes.truncate(notes);
        let mut set = flags(state);
        // What it is made of comes after that, in comments, as if they were none: but they say
        // nothing about the next one.
        let own = match (part.kind, part.own.as_slice()) {
            (PartKind::Styled, [own]) => {
                let end = std::mem::replace(&mut self.count, count);
                let drawn = self.pictures.split_off(pictures);
                let mut own_state = state.clone();
                let art = self.object(own, &mut own_state);
                self.count = end;
                let made = art.map(|art| MadeOf {
                    art,
                    flags: flags(&own_state),
                    pictures: self.pictures.split_off(pictures),
                    notes: self.notes.split_off(notes),
                });
                self.pictures.truncate(pictures);
                self.notes.truncate(notes);
                self.pictures.extend(drawn);
                made
            }
            _ => None,
        };
        let mut name = self.name(part);
        if part.kind == PartKind::Plugin && self.is_seen_as_a_whole(part) {
            self.follow(part.about.clone(), state);
            set.extend(seen(&state.look));
        }
        if part.kind == PartKind::Styled {
            // (What is said there in no comment holds for those after it.)
            self.follow(part.about.clone(), state);
        }
        let kind = match part.kind {
            PartKind::Styled => {
                let own = own?;
                name = own.art.name.clone();
                set.extend(own.flags);
                if let Some(whole) = self.of_whole(part, &own.art, &objects) {
                    self.pictures.truncate(pictures);
                    self.pictures.extend(own.pictures);
                    self.notes.extend(own.notes);
                    return Some(whole);
                }
                let own = own.art;
                let look = self.of_look(part, &own, &objects);
                if let Some(plain) = look.or_else(|| painted_again(&own, &objects)) {
                    // (Its shadow is made anew.)
                    self.pictures.truncate(pictures);
                    return Some(plain);
                }
                self.note(KeptKind::Appearance, name.as_ref());
                "unknown"
            }
            _ => {
                let of = String::from_utf8_lossy(&self.data[after..part.about.start]).into_owned();
                let (what, kind) = [
                    ("(Adobe Path Blends)", KeptKind::Blend, "blend"),
                    ("(Adobe Deform Plugin)", KeptKind::Envelope, "envelope"),
                    ("(Adobe Planar Group)", KeptKind::LivePaint, "live_paint"),
                ]
                .into_iter()
                .find(|(plugin, ..)| of.contains(plugin))
                .map_or((KeptKind::Plugin, "unknown"), |(_, what, kind)| {
                    (what, kind)
                });
                self.note(what, name.as_ref());
                kind
            }
        };
        set.insert("live:kind".into(), Value::Enum(kind.into()));
        // (What it draws is one group, hidden and locked with it.)
        if let [
            NewArt {
                kind: NewKind::Group { objects: inside },
                set: said,
                mask: None,
                ..
            },
        ] = objects.as_mut_slice()
            && said
                .iter()
                .all(|(k, v)| k == "ai:of" || set.get(k) == Some(v))
        {
            objects = std::mem::take(inside);
        }
        // What is in it is written with it.
        objects.iter_mut().for_each(forget);
        if objects.is_empty() {
            objects.push(empty());
        }
        Some(NewArt {
            kind: NewKind::Group { objects },
            name,
            set,
            mask: None,
            effects: Vec::new(),
        })
    }

    /// The looks of the document, and the name of the one that `part` has.
    fn look_name(&mut self, part: &Part) -> Option<(Rc<Styles>, String)> {
        let about = self.lines(part.about.clone());
        let named = about.iter().rev().find_map(|l| l.strip_suffix(" XW"))?;
        let named = quoted(named.split_once(' ')?.1)?;
        Some((self.looks(), named))
    }

    /// `own`, which is no path, with the effects of its look, and the fills and strokes it has beside
    /// those of what is in it.
    fn of_whole(&mut self, part: &Part, own: &NewArt, drawn: &[NewArt]) -> Option<NewArt> {
        // (In comments nothing says what a plug-in's object is made of.)
        fn is_plugins(part: &Part) -> bool {
            let mut inside = part.parts.iter().chain(&part.own);
            part.kind == PartKind::Plugin || inside.any(is_plugins)
        }
        if matches!(own.kind, NewKind::Path { .. }) || part.own.iter().any(is_plugins) {
            return None;
        }
        let (styles, named) = self.look_name(part)?;
        let look = styles.painted(&named, &self.setup)?;
        if look.items.is_empty() && look.effects.is_empty() {
            return None;
        }
        // (Where a gradient of all of it is, or how far a brush goes, nothing says.)
        let is_flat = |i: &super::style::Painted<'_>| {
            let op = if i.stroke { "s" } else { "f" };
            i.look.gradient(i.stroke, &self.setup).is_none()
                && i.look.patterns(op).iter().all(Option::is_none)
                && i.brush.is_none()
                && i.arrows.iter().all(Option::is_none)
        };
        let has_inside = matches!(own.kind, NewKind::Group { .. } | NewKind::Text { .. });
        if !look.items.iter().all(|i| has_inside && is_flat(i)) {
            return None;
        }
        let is_soft = |e: &NewEffect| bae_draw::effects::is_soft_name(&e.effect);
        // (Where letters are nothing here says: about their middle nothing can be turned.)
        let goes_by_place = |e: &NewEffect| {
            let all = [bae_draw::effects::TRANSFORM, bae_draw::effects::SHAPE];
            all.contains(&e.effect.as_str()) || bae_draw::effects::is_made_name(&e.effect)
        };
        let mut of_each = look.items.iter().flat_map(|i| &i.effects);
        let known = look.effects.iter().all(is_soft) && of_each.clone().all(is_soft)
            || match own.kind {
                NewKind::Group { .. } => {
                    let seen = look.items.iter().filter(|i| !i.hidden);
                    let done = seen.map(|i| {
                        let all = i.effects.iter().chain(&look.effects).cloned();
                        (all.collect::<Vec<_>>(), beyond(i))
                    });
                    let mut done: Vec<_> = done.collect();
                    done.push((look.effects.clone(), 0.0));
                    let done: Vec<(&[NewEffect], f64)> =
                        done.iter().map(|(e, a)| (e.as_slice(), *a)).collect();
                    covers_as(own, &done, drawn)
                }
                NewKind::Text { .. } => {
                    !look.effects.iter().any(goes_by_place) && !of_each.any(goes_by_place)
                }
                _ => false,
            };
        if !known {
            return None;
        }
        let mut art = own.clone();
        art.effects.clear();
        if !look.items.is_empty() {
            let (set, mut order) = self.look_set(&look.items, Point::ZERO, None)?;
            art.effects = of_items(&look.items, &order);
            let at = look.contents.unwrap_or(order.len());
            order.insert(at, bae_draw::look::CONTENTS.to_owned());
            art.set.extend(set);
            art.set
                .insert("look".into(), Value::String(order.join(" ")));
        }
        art.effects.extend(look.effects);
        let mut whole = Look::default();
        (whole.opacity, whole.blend) = look.whole;
        art.set.remove("transform:opacity");
        art.set.remove("blend_mode");
        art.set.extend(seen(&whole));
        let [isolated, knockout] = look.apart;
        if isolated {
            art.set.insert("isolated".into(), Value::Bool(true));
        }
        if knockout {
            art.set.insert("knockout".into(), Value::Enum("on".into()));
        }
        if let Some(style) = self.graphic_style(&named) {
            art.set.insert("style".into(), style);
        }
        Some(art)
    }

    /// The object `own` with the fills and strokes its look has, if that is all it does. `drawn`:
    /// what it draws, which says where gradients and patterns are.
    fn of_look(&mut self, part: &Part, own: &NewArt, drawn: &[NewArt]) -> Option<NewArt> {
        let NewKind::Path { outline } = &own.kind else {
            return None;
        };
        let (styles, named) = self.look_name(part)?;
        let look = styles.painted(&named, &self.setup)?;
        let (items, (opacity, blend), effects) = (look.items, look.whole, look.effects);
        // (With effects nothing here says how far a brush goes.)
        let has_brush = |i: &super::style::Painted<'_>| {
            i.brush.is_some() || i.arrows.iter().any(Option::is_some)
        };
        let is_soft = |e: &NewEffect| bae_draw::effects::is_soft_name(&e.effect);
        let all_soft =
            |i: &super::style::Painted<'_>| i.effects.iter().chain(&effects).all(is_soft);
        if items.iter().any(|i| has_brush(i) && !all_soft(i)) {
            return None;
        }
        // What is done to each of them: that alone, and what is done to all.
        let is_seen = |i: &&super::style::Painted<'_>| !i.hidden;
        let done = items.iter().filter(is_seen).map(|i| {
            let all: Vec<NewEffect> = i.effects.iter().chain(&effects).cloned().collect();
            (all, beyond(i))
        });
        let mut done: Vec<(Vec<NewEffect>, f64)> = done.collect();
        if items.iter().all(|i| i.effects.is_empty()) {
            let most = done.iter().fold(0.0, |a: f64, (_, b)| a.max(*b));
            done = vec![(effects.clone(), most)];
        }
        let done: Vec<(&[NewEffect], f64)> = done.iter().map(|(e, a)| (e.as_slice(), *a)).collect();
        if done.iter().any(|(all, _)| !all.is_empty()) && !covers_as(own, &done, drawn) {
            return None;
        }
        let middle = place::bez_path(outline).bounding_box().center();
        let mut art = own.clone();
        let (set, order) = self.look_set(&items, middle, Some(drawn))?;
        art.effects = of_items(&items, &order);
        art.effects.extend(effects);
        art.set.extend(set);
        art.set.remove("transform:opacity");
        art.set.remove("blend_mode");
        let mut whole = Look::default();
        (whole.opacity, whole.blend) = (opacity, blend);
        art.set.extend(seen(&whole));
        art.set.extend(order_of(&order));
        if let Some(style) = self.graphic_style(&named) {
            art.set.insert("style".into(), style);
        }
        Some(art)
    }

    /// The attributes of these fills and strokes, and their names, the topmost first. `drawn`: what
    /// they draw, which says where gradients and patterns are; `middle`: of what they are on.
    #[allow(clippy::type_complexity)]
    fn look_set(
        &mut self,
        items: &[super::style::Painted<'_>],
        middle: Point,
        drawn: Option<&[NewArt]>,
    ) -> Option<(BTreeMap<String, Value>, Vec<String>)> {
        // Those of what it draws, topmost first.
        fn placed<'n>(all: &'n [NewArt], base: &str, out: &mut Vec<&'n BTreeMap<String, Value>>) {
            for one in all {
                let kind = one.set.get(&format!("{base}:kind")).and_then(Value::as_str);
                if matches!(kind, Some("gradient" | "pattern")) {
                    out.push(&one.set);
                }
                if let NewKind::Group { objects } = &one.kind {
                    placed(objects, base, out);
                }
            }
        }
        let mut all = BTreeMap::new();
        let mut order: Vec<String> = Vec::new();
        for (stroke, base) in [(true, "stroke"), (false, "fill")] {
            let op = if stroke { "s" } else { "f" };
            let is_placed = |look: &Look| {
                look.gradient(stroke, &self.setup).is_some()
                    || look.patterns(op).iter().any(Option::is_some)
            };
            let mut there = Vec::new();
            placed(drawn.unwrap_or_default(), base, &mut there);
            let own = items.iter().filter(|i| i.stroke == stroke && !i.hidden);
            if own.filter(|i| is_placed(i.look)).count() != there.len() {
                return None;
            }
        }
        let mut counts = [0; 2];
        let mut taken = [0; 2];
        for item in items {
            let (n, base, op) = match item.stroke {
                true => (1, "stroke", "s"),
                false => (0, "fill", "f"),
            };
            counts[n] += 1;
            let name = match counts[n] {
                1 => base.to_owned(),
                count => format!("{base}_{count}"),
            };
            let is_placed = item.look.gradient(item.stroke, &self.setup).is_some()
                || item.look.patterns(op).iter().any(Option::is_some);
            let mut set = BTreeMap::new();
            if is_placed && !item.hidden {
                let mut there = Vec::new();
                placed(drawn.unwrap_or_default(), base, &mut there);
                let own = there[taken[n]].iter();
                taken[n] += 1;
                let own = own.filter(|(attr, _)| attr.starts_with(&format!("{base}:")));
                set.extend(own.map(|(attr, value)| (attr.clone(), value.clone())));
            } else {
                let state = State {
                    look: item.look.clone(),
                    locked: false,
                    overprint: [false; 2],
                };
                // (Where the gradient of one that is not seen is, nothing says.)
                let notes = self.notes.len();
                self.paint(&mut set, &state, op, middle, None);
                self.notes.truncate(notes);
            }
            for name in item.arrows.into_iter().flatten() {
                self.arrow(name)?;
            }
            let mut put = |what: &str, value: Value| {
                set.insert(format!("{base}:{what}"), value);
            };
            if item.even_odd {
                put("fill_rule", Value::Enum("even_odd".into()));
            }
            if item.opacity != 1.0 {
                put("opacity", Value::Float((item.opacity * 1e8).round() / 1e6));
            }
            if item.blend != BlendMode::Normal {
                put("blend_mode", Value::Enum(blend_token(item.blend).into()));
            }
            if item.hidden {
                put("visible", Value::Bool(false));
            }
            if let Some(inside) = item.side {
                let side = if inside { "inside" } else { "outside" };
                put("align", Value::Enum(side.into()));
            }
            if let Some((tool, name, settings)) = item.brush {
                let is = |said: &brushes::Said| {
                    said.tool == tool && said.name == name && said.is_as(settings)
                };
                let number = self.brushes.iter().position(|(said, _)| is(said))?;
                put("brush", Value::PrimRef(brushes::brush_path(number)));
            }
            if item.fitted {
                put("dash_align", Value::Bool(true));
            }
            for (name, attr) in item.arrows.into_iter().zip(["arrow_start", "arrow_end"]) {
                if let Some(name) = name {
                    put(attr, Value::String(name.to_owned()));
                }
            }
            for (attr, value) in set {
                let what = &attr[base.len()..];
                all.insert(format!("{name}{what}"), value);
            }
            order.push(name);
        }
        (!order.is_empty()).then_some((all, order))
    }

    /// For something that cannot be shown: it is there all the same.
    fn nothing(&self, name: Option<String>, mut set: BTreeMap<String, Value>) -> NewArt {
        set.insert("live:kind".into(), Value::Enum("unknown".into()));
        NewArt {
            kind: NewKind::Group {
                objects: vec![empty()],
            },
            name,
            set,
            mask: None,
            effects: Vec::new(),
        }
    }

    fn mask(&mut self, mask: &MaskPart, state: &State, on: &NewArt) -> Option<Box<NewMask>> {
        let count = self.count;
        let mut state = state.clone();
        let mut objects = self.objects(&mask.parts, &mut state);
        self.count = count;
        objects.iter_mut().for_each(forget);
        // (Illustrator has all of it in a group.)
        if let [
            NewArt {
                kind: NewKind::Group { objects: inside },
                name: None,
                set,
                mask: None,
                effects: _,
            },
        ] = objects.as_mut_slice()
            && set.is_empty()
        {
            objects = std::mem::take(inside);
        }
        // Into the numbers of what has it.
        let middle = match &on.kind {
            NewKind::Path { outline } => place::bez_path(outline).bounding_box().center(),
            _ => Point::ZERO,
        };
        if middle != Point::ZERO {
            objects.iter_mut().for_each(|o| moved(o, -middle.to_vec2()));
        }
        let mut set = BTreeMap::new();
        for (attr, value, usual) in [
            ("clip", mask.clipping, true),
            ("inverted", mask.inverted, false),
        ] {
            if value != usual {
                set.insert(attr.to_owned(), Value::Bool(value));
            }
        }
        Some(Box::new(NewMask { objects, set }))
    }
}

/// How many objects of the file there are in `part`, with itself, as [`Reader::object`] counts.
pub(super) fn number_of(part: &Part) -> usize {
    let inside = match part.kind {
        // (Read as one.)
        PartKind::Compound => 0,
        _ => part.parts.iter().chain(&part.own).map(number_of).sum(),
    };
    usize::from(!part.paired) + inside
}

/// Without where in the file it is.
fn forget(art: &mut NewArt) {
    art.set.remove("ai:of");
    if let NewKind::Group { objects } | NewKind::Layer { objects } = &mut art.kind {
        objects.iter_mut().for_each(forget);
    }
}

fn moved(art: &mut NewArt, by: Vec2) {
    let at = match &mut art.kind {
        NewKind::Path { outline } => {
            for a in outline.contours.iter_mut().flat_map(|c| &mut c.anchors) {
                a.at = [a.at[0] + by.x, a.at[1] + by.y];
            }
            return;
        }
        NewKind::Group { objects } | NewKind::Layer { objects } => {
            objects.iter_mut().for_each(|o| moved(o, by));
            return;
        }
        NewKind::Shape { at, .. }
        | NewKind::Text { at, .. }
        | NewKind::Image { at, .. }
        | NewKind::Instance { at, .. } => at,
    };
    *at = [at[0] + by.x, at[1] + by.y];
}

/// What says that fills and strokes are in this order, where that is not the usual one.
fn order_of(order: &[String]) -> Option<(String, Value)> {
    let usual = order == ["stroke", "fill"] || order == ["stroke"] || order == ["fill"];
    (!usual).then(|| ("look".into(), Value::String(order.join(" "))))
}

/// The box of a brush: what is lowest in its artwork, if that is not painted.
fn frame(objects: &[NewArt]) -> Option<Rect> {
    let lowest = objects.last()?;
    match &lowest.kind {
        NewKind::Group { objects } => frame(objects),
        NewKind::Path { outline } => {
            let is_painted = ["fill:kind", "stroke:kind"]
                .iter()
                .any(|kind| lowest.set.contains_key(*kind));
            (!is_painted).then(|| place::bez_path(outline).bounding_box())
        }
        _ => None,
    }
}

/// What paths cover, with their strokes.
fn covered(objects: &[NewArt]) -> Option<Rect> {
    let one = |art: &NewArt| match &art.kind {
        NewKind::Path { outline } => {
            let own = place::bez_path(outline).bounding_box();
            let width = art.set.get("stroke:width").and_then(Value::as_f64);
            let has = art.set.contains_key("stroke:kind");
            let wide = if has { width.unwrap_or(1.0) / 2.0 } else { 0.0 };
            Some(own.inflate(wide, wide))
        }
        NewKind::Group { objects } => covered(objects),
        _ => None,
    };
    objects.iter().filter_map(one).reduce(|a, b| a.union(b))
}

/// What an object with a look is made of.
struct MadeOf {
    art: NewArt,
    /// Whether it is locked and hidden.
    flags: BTreeMap<String, Value>,
    pictures: Vec<AiImage>,
    notes: Vec<Kept>,
}

/// How far it goes beyond the outline.
fn beyond(item: &super::style::Painted<'_>) -> f64 {
    match (item.stroke, item.side) {
        (false, _) => 0.0,
        (_, None) => item.look.style.width / 2.0,
        (_, Some(inside)) => item.look.style.width * f64::from(u8::from(!inside)),
    }
}

/// What is done to one of `items` alone; `names`: what these are called now.
fn of_items(items: &[super::style::Painted<'_>], names: &[String]) -> Vec<NewEffect> {
    let all = items.iter().zip(names);
    let own = all.flat_map(|(item, name)| {
        let on = |effect: &NewEffect| NewEffect {
            on: Some(name.clone()),
            ..effect.clone()
        };
        item.effects.iter().map(on).collect::<Vec<_>>()
    });
    own.collect()
}

/// Whether `own` with these effects covers what Illustrator drew for it: else they do something
/// else there than here (by chance, or with settings of another version). `done`: what is done to
/// each of its fills and strokes, and how far that goes beyond it (a group has none).
fn covers_as(own: &NewArt, done: &[(&[NewEffect], f64)], drawn: &[NewArt]) -> bool {
    fn outlines(art: &NewArt, out: &mut Vec<BezPath>) {
        match &art.kind {
            NewKind::Path { outline } => out.push(place::bez_path(outline)),
            NewKind::Group { objects } => objects.iter().for_each(|o| outlines(o, out)),
            _ => {}
        }
    }
    fn all(art: &[NewArt]) -> Option<Rect> {
        let one = |one: &NewArt| match &one.kind {
            NewKind::Path { outline } => Some(place::bez_path(outline).bounding_box()),
            NewKind::Group { objects } => all(objects),
            _ => None,
        };
        art.iter().filter_map(one).reduce(|a, b| a.union(b))
    }
    if done
        .iter()
        .flat_map(|(effects, _)| *effects)
        .all(|e| bae_draw::effects::is_soft_name(&e.effect))
    {
        // (The outline is as it was.)
        return true;
    }
    let mut paths = Vec::new();
    outlines(own, &mut paths);
    let areas = done.iter();
    let areas = areas.filter_map(|(all, around)| {
        // (Where its strokes are seen the area is larger.)
        bae_draw::effects::covered(&paths, all, *around)
    });
    let now = areas.reduce(|a, b| a.union(b));
    let Some((now, was)) = now.zip(all(drawn)) else {
        return false;
    };
    let near = 0.3 + 0.004 * was.width().max(was.height());
    let off = |a: f64, b: f64| (a - b).abs() < near;
    off(now.x0, was.x0) && off(now.y0, was.y0) && off(now.x1, was.x1) && off(now.y1, was.y1)
}

/// A dot that is not painted.
fn empty() -> NewArt {
    let dot = Contour {
        closed: false,
        anchors: vec![Anchor::default()],
    };
    NewArt {
        kind: NewKind::Path {
            outline: Outline::new(vec![dot]),
        },
        name: None,
        set: BTreeMap::new(),
        mask: None,
        effects: Vec::new(),
    }
}

/// The object `own` with the fills and strokes that its look from the Appearance panel has, where
/// that only paints the same outline several times.
fn painted_again(own: &NewArt, drawn: &[NewArt]) -> Option<NewArt> {
    let NewKind::Path { outline } = &own.kind else {
        return None;
    };
    let (drawn, whole) = match drawn {
        [
            NewArt {
                kind: NewKind::Group { objects },
                set,
                mask: None,
                ..
            },
        ] => (objects.as_slice(), Some(set)),
        _ => (drawn, None),
    };
    let same = |other: &Outline| {
        let near =
            |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3;
        let counts = |o: &Outline| -> Vec<_> {
            o.contours
                .iter()
                .map(|c| (c.closed, c.anchors.len()))
                .collect()
        };
        counts(other) == counts(outline)
            && other
                .anchors()
                .zip(outline.anchors())
                .all(|(a, b)| near(a.at, b.at) && near(a.into, b.into) && near(a.out, b.out))
    };
    let mut art = own.clone();
    let mut order: Vec<String> = Vec::new();
    let mut counts = [0; 2];
    for one in drawn {
        let NewKind::Path { outline } = &one.kind else {
            return None;
        };
        let plain = one.mask.is_none() && !one.set.contains_key("clips");
        if !plain || !same(outline) {
            return None;
        }
        // Opacity and blending are each item's own.
        let own = |attr: &str| one.set.get(attr).cloned();
        for (n, base) in ["stroke", "fill"].into_iter().enumerate() {
            let prefix = format!("{base}:");
            if !one.set.contains_key(&format!("{base}:kind")) {
                continue;
            }
            counts[n] += 1;
            let item = match counts[n] {
                1 => base.to_owned(),
                n => format!("{base}_{n}"),
            };
            for (attr, value) in &one.set {
                if let Some(what) = attr.strip_prefix(&prefix) {
                    art.set.insert(format!("{item}:{what}"), value.clone());
                }
            }
            for (attr, what) in [
                ("transform:opacity", "opacity"),
                ("blend_mode", "blend_mode"),
            ] {
                if let Some(value) = own(attr) {
                    art.set.insert(format!("{item}:{what}"), value);
                }
            }
            order.push(item);
        }
    }
    if order.is_empty() {
        return None;
    }
    // Of all of them together.
    for attr in ["transform:opacity", "blend_mode"] {
        art.set.remove(attr);
        if let Some(value) = whole.and_then(|w| w.get(attr)) {
            art.set.insert(attr.into(), value.clone());
        }
    }
    if order != ["stroke", "fill"] && order != ["stroke"] && order != ["fill"] {
        art.set
            .insert("look".into(), Value::String(order.join(" ")));
    }
    Some(art)
}

impl State {
    fn line(&mut self, args: &str, op: &str, setup: &Setup) {
        match op {
            "A" => self.locked = args == "1",
            "O" => self.overprint[0] = args == "1",
            "R" => self.overprint[1] = args == "1",
            _ => _ = self.look.line(args, op, setup),
        }
    }
}

/// Whether it is hidden, or locked.
fn flags(state: &State) -> BTreeMap<String, Value> {
    let mut set = BTreeMap::new();
    if state.look.hidden {
        set.insert("visible".into(), Value::Bool(false));
    }
    if state.locked {
        set.insert("locked".into(), Value::Bool(true));
    }
    set
}

/// How it is seen as a whole.
fn seen(look: &Look) -> BTreeMap<String, Value> {
    let mut set = BTreeMap::new();
    if look.opacity != 1.0 {
        let percent = (look.opacity * 1e8).round() / 1e6;
        set.insert("transform:opacity".into(), Value::Float(percent));
    }
    if look.blend != BlendMode::Normal {
        set.insert(
            "blend_mode".into(),
            Value::Enum(blend_token(look.blend).into()),
        );
    }
    set
}

/// Where `g` runs and of what kind it is, without its colors; `to`: from its numbers to those of the
/// object that it paints.
pub(crate) fn gradient(g: &Gradient, to: Affine, put: &mut impl FnMut(&str, Value)) {
    let to = to * g.transform;
    let [a, b, c, d, ..] = to.as_coeffs();
    // (What a symbol has upside down is only somewhere else.)
    let mirrored = (a + d).abs() < 1e-9 && (b - c).abs() < 1e-9;
    let linear = match mirrored {
        true => Affine::IDENTITY,
        false => Affine::new([a, b, c, d, 0.0, 0.0]),
    };
    // (Its scale and rotation are about the object's own origin.)
    let own = |p: Point| {
        let p = linear.inverse() * (to * p);
        Value::Vec2([p.x, p.y])
    };
    let wide = a.hypot(b);
    if linear != Affine::IDENTITY && wide > 0.0 {
        let high = (a * d - b * c) / wide;
        put("gradient_scale", Value::Vec2([wide * 100.0, high * 100.0]));
        put("gradient_rotation", Value::Float(b.atan2(a).to_degrees()));
    }
    put("start_point", own(g.start));
    put("end_point", own(g.end));
    if let GradientKind::Radial {
        highlight_length,
        highlight_angle,
    } = g.kind
    {
        put("gradient_type", Value::Enum("radial".into()));
        if highlight_length != 0.0 {
            let highlight_angle = if mirrored {
                -highlight_angle
            } else {
                highlight_angle
            };
            put("highlight_length", Value::Float(highlight_length));
            put("highlight_angle", Value::Float(highlight_angle));
        }
    }
}

/// `text` where `to` has it, with what of that is not in the text itself in `set`.
pub(crate) fn text_art(text: &AiText, to: Affine, set: &mut BTreeMap<String, Value>) -> NewKind {
    let own = to * Affine::translate((text.position[0], text.position[1])) * text.axes();
    set.extend(transform(own));
    if let Some(path) = &text.path {
        let [from, to] = path.margins;
        let mut put = |attr: &str, v: f64| {
            if v != 0.0 {
                set.insert(attr.to_owned(), Value::Float(v));
            }
        };
        put("text:path_from", from);
        put("text:path_to", to);
        if path.reversed {
            set.insert("text:path_flipped".into(), Value::Bool(true));
        }
    }
    let along = text.path.as_ref().map(|p| &p.path);
    let along = along.or(text.shape.as_deref());
    let along = along.map(|p| outline_of(&bae_vector::path::to_bez_path(p)));
    let at = own * Point::ZERO;
    NewKind::Text {
        at: [at.x, at.y],
        source: Box::new(crate::letters::document_of(text)),
        along,
    }
}

/// What `to` does beside putting it somewhere.
pub(crate) fn transform(to: Affine) -> BTreeMap<String, Value> {
    let was = place::Placed {
        position: [0.0; 2],
        anchor: [0.0; 2],
        scale: [100.0; 2],
        rotation: 0.0,
        skew: 0.0,
    };
    let [a, b, c, d, ..] = to.as_coeffs();
    let now = was.after(Affine::new([a, b, c, d, 0.0, 0.0]));
    let changes = now.changes(&was).into_iter();
    changes
        .map(|(attr, value)| (attr.to_owned(), value))
        .collect()
}

pub(crate) fn stroke_style(style: &bae_vector::StrokeStyle, put: &mut impl FnMut(&str, Value)) {
    put("width", Value::Float(style.width));
    let cap = match style.cap {
        LineCap::Butt => None,
        LineCap::Round => Some("round"),
        LineCap::Projecting => Some("projecting"),
    };
    let join = match style.join {
        LineJoin::Miter => None,
        LineJoin::Round => Some("round"),
        LineJoin::Bevel => Some("bevel"),
    };
    for (what, value) in [("line_cap", cap), ("line_join", join)] {
        if let Some(value) = value {
            put(what, Value::Enum(value.into()));
        }
    }
    if style.miter_limit != 10.0 {
        put("miter_limit", Value::Float(style.miter_limit));
    }
    if !style.dashes.is_empty() {
        put("dashes", Value::FloatList(style.dashes.clone()));
        if style.dash_offset != 0.0 {
            put("dash_offset", Value::Float(style.dash_offset));
        }
    }
}

// ---------------------------------------------------------------- outlines

#[derive(Default)]
struct Drawn {
    outline: Outline,
    /// How it is painted: that of the last contour.
    op: String,
    clips: bool,
    guide: bool,
    state: Option<State>,
}

/// `x y m`, `x y L`, `x1 y1 x2 y2 x y C`, with one control on its end `V`, `Y`; a small letter: the
/// handles there are in one line.
fn point(contour: &mut Contour, op: &str, n: &[f64], place: &impl Fn(f64, f64) -> [f64; 2]) {
    let at = |i: usize| place(n[i], n[i + 1]);
    let from = |p: [f64; 2], a: [f64; 2]| [p[0] - a[0], p[1] - a[1]];
    let (first, second, to) = match (op, n.len()) {
        ("C" | "c", 6) => (Some(at(0)), Some(at(2)), at(4)),
        ("V" | "v", 4) => (None, Some(at(0)), at(2)),
        ("Y" | "y", 4) => (Some(at(0)), None, at(2)),
        ("m" | "L" | "l", 2) => (None, None, at(0)),
        _ => return,
    };
    if let (Some(first), Some(last)) = (first, contour.anchors.last_mut()) {
        last.out = from(first, last.at);
    }
    contour.anchors.push(Anchor {
        at: to,
        into: second.map_or([0.0; 2], |s| from(s, to)),
        smooth: op != "m" && op.as_bytes()[0].is_ascii_lowercase(),
        ..Anchor::default()
    });
}

/// Ends it; closed, its last point is the first.
fn end(contour: &mut Contour, closed: bool) {
    contour.closed = closed;
    let all = &mut contour.anchors;
    if closed
        && let [first, .., last] = all.as_mut_slice()
        && last.at == first.at
    {
        (first.into, first.smooth) = (last.into, last.smooth);
        all.pop();
    }
}

pub(crate) fn outline_of(path: &bae_vector::kurbo::BezPath) -> Outline {
    use bae_vector::kurbo::PathEl;
    let mut contours: Vec<Contour> = Vec::new();
    for el in path.elements() {
        let place = |x: f64, y: f64| [x, y];
        match (el, contours.last_mut()) {
            (PathEl::MoveTo(p), _) => {
                contours.push(Contour::default());
                let new = contours.last_mut().expect("just added");
                point(new, "m", &[p.x, p.y], &place);
            }
            (PathEl::LineTo(p), Some(c)) => point(c, "L", &[p.x, p.y], &place),
            (PathEl::QuadTo(q, p), Some(c)) => {
                let from = c
                    .anchors
                    .last()
                    .map_or(Point::ZERO, |a| Point::from((a.at[0], a.at[1])));
                let (a, b) = (from.lerp(*q, 2.0 / 3.0), p.lerp(*q, 2.0 / 3.0));
                point(c, "C", &[a.x, a.y, b.x, b.y, p.x, p.y], &place);
            }
            (PathEl::CurveTo(a, b, p), Some(c)) => {
                point(c, "C", &[a.x, a.y, b.x, b.y, p.x, p.y], &place);
            }
            (PathEl::ClosePath, Some(c)) => end(c, true),
            (_, None) => {}
        }
    }
    Outline::new(contours)
}
