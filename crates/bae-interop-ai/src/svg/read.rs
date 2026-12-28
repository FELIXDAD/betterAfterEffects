//! Reads an SVG: what an artboard of Illustrator's can have of it. All of it is on one page as large
//! as the SVG says, a pixel is a point.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use bae_vector::kurbo::{Affine, BezPath, Point, Rect, Shape as _, Vec2};
use bae_vector::path::from_bez_path;
use bae_vector::{
    BlendMode, Brush, Composite, FillRule, Gradient, GradientKind, GradientStop, LineCap, LineJoin,
    Paint, PaintKind, StrokeStyle,
};
use roxmltree::{Document, Node, ParsingOptions};

use super::css::{self, Rule};
use super::texts;
use crate::doc::{
    AiDocument, AiEffect, AiGroup, AiImage, AiItem, AiLayer, AiLight, AiMask, AiPath, AiTile,
    Artboard, SourceFormat,
};
use crate::error::Error;
use crate::flat::{Stroked, stroked};
use crate::native::place_gradient;
use crate::unlike::{Difference, Unlike};

/// Groups in groups, and symbols that show others.
const DEEPEST: usize = 100;
/// Objects that a file makes: a small one can show itself in itself very often.
const MOST: usize = 1_000_000;
/// The largest side of a pattern's piece, in pixels.
const LARGEST: f64 = 4096.0;

pub(super) type Rgba = [f32; 4];

/// Reads `bytes`. `folder`: where it is, for the pictures beside it.
pub fn read(name: &str, bytes: &[u8], folder: Option<&Path>) -> Result<AiDocument, Error> {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_start_matches('\u{feff}').trim_start();
    let options = ParsingOptions {
        // Illustrator's own begin with one.
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    let xml = Document::parse_with_options(text, options)
        .map_err(|e| Error::Malformed(format!("not whole XML: {e}")))?;
    let root = xml.root_element();
    if root.tag_name().name() != "svg" {
        return Err(Error::UnknownFormat(name.to_owned()));
    }
    let styles = root.descendants().filter(|n| is(*n, "style"));
    let styles = styles.flat_map(|n| n.children()).filter_map(|n| n.text());
    let svg = Svg {
        rules: css::rules(styles),
        ids: root
            .descendants()
            .filter_map(|n| Some((n.attribute("id")?, n)))
            .collect(),
        folder,
        depth: Cell::new(0),
        count: Cell::new(0),
        unlike: RefCell::new(Vec::new()),
        fonts: RefCell::new(Vec::new()),
    };
    let (size, to) = page(root);
    let first = Style {
        view: view_of(root, size),
        ..Style::default()
    };
    let first = svg.style(root, &first);
    let mut board = Artboard::new(name, size);
    board.layers = svg.layers(root, to, &first, name);
    Ok(AiDocument {
        name: name.to_owned(),
        source: SourceFormat::Svg,
        artboards: vec![board],
        warnings: Vec::new(),
        unlike: svg.unlike.into_inner(),
    })
}

pub(super) fn is(node: Node<'_, '_>, name: &str) -> bool {
    node.is_element() && node.tag_name().name() == name
}

/// The numbers in `text`, however they are parted: `1,2-3.5.5e3` has four.
pub(super) fn numbers(text: &str) -> Vec<f64> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(|c: char| c.is_ascii_digit() || matches!(c, '-' | '+' | '.')) {
        rest = &rest[at..];
        let end = number_end(rest);
        if let Ok(number) = rest[..end].parse() {
            out.push(number);
        }
        rest = &rest[end.max(1)..];
    }
    out
}

/// Where the number ends that `text` begins with.
fn number_end(text: &str) -> usize {
    let all = text.as_bytes();
    let digits = |mut at: usize| {
        while all.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
        at
    };
    let mut at = digits(usize::from(matches!(all.first(), Some(b'-' | b'+'))));
    if all.get(at) == Some(&b'.') {
        at = digits(at + 1);
    }
    if matches!(all.get(at), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(all.get(at + 1), Some(b'-' | b'+')));
        let end = digits(at + 1 + sign);
        // (`2em` is no power of ten.)
        if end > at + 1 + sign {
            at = end;
        }
    }
    at
}

/// A length in points. `whole`: what a percent is of. A pixel is a point, as in Illustrator, and an
/// inch is an inch.
pub(super) fn length(text: &str, whole: f64, font_size: f64) -> Option<f64> {
    let text = text.trim();
    let end = number_end(text);
    let number: f64 = text[..end].parse().ok()?;
    let by = match text[end..].trim() {
        "%" => whole / 100.0,
        "in" => 72.0,
        "cm" => 72.0 / 2.54,
        "mm" => 72.0 / 25.4,
        "Q" => 72.0 / 101.6,
        "pc" => 12.0,
        "em" | "rem" => font_size,
        "ex" | "ch" => font_size / 2.0,
        _ => 1.0,
    };
    Some(number * by)
}

/// How large the page is, and where on it what is in the SVG goes.
fn page(root: Node<'_, '_>) -> ([f64; 2], Affine) {
    let seen = view_box(root);
    let usual = seen.map_or([300.0, 150.0], |v| [v.width(), v.height()]);
    let side = |what: &str, i: usize| {
        let text = root.attribute(what)?;
        let side = length(text, usual[i], 16.0)?;
        (side > 0.0 && !text.trim().ends_with('%')).then_some(side)
    };
    let size = match (side("width", 0), side("height", 1)) {
        (Some(w), Some(h)) => [w, h],
        (Some(w), None) if usual[0] > 0.0 => [w, w * usual[1] / usual[0]],
        (None, Some(h)) if usual[1] > 0.0 => [h * usual[0] / usual[1], h],
        _ => usual,
    };
    (size, seen_in(root, seen, size))
}

fn view_box(node: Node<'_, '_>) -> Option<Rect> {
    let numbers = numbers(node.attribute("viewBox")?);
    match numbers.as_slice() {
        [x, y, w, h] if *w > 0.0 && *h > 0.0 => Some(Rect::new(*x, *y, x + w, y + h)),
        _ => None,
    }
}

/// What percents in it are of.
fn view_of(node: Node<'_, '_>, size: [f64; 2]) -> [f64; 2] {
    view_box(node).map_or(size, |v| [v.width(), v.height()])
}

/// From the coordinates `seen` is said in to a frame of `size`.
fn seen_in(node: Node<'_, '_>, seen: Option<Rect>, size: [f64; 2]) -> Affine {
    let Some(seen) = seen else {
        return Affine::IDENTITY;
    };
    let how = node.attribute("preserveAspectRatio").unwrap_or_default();
    fitted(seen, size, how)
}

/// From `from` to a frame of `size` as `how`, a `preserveAspectRatio`, says.
fn fitted(from: Rect, size: [f64; 2], how: &str) -> Affine {
    let [w, h] = [size[0] / from.width(), size[1] / from.height()];
    let to = |x: f64, y: f64, w: f64, h: f64| {
        Affine::translate((x, y))
            * Affine::scale_non_uniform(w, h)
            * Affine::translate((-from.x0, -from.y0))
    };
    if how.contains("none") {
        return to(0.0, 0.0, w, h);
    }
    let by = if how.contains("slice") {
        w.max(h)
    } else {
        w.min(h)
    };
    let part = |min: &str, max: &str| match () {
        () if how.contains(min) => 0.0,
        () if how.contains(max) => 1.0,
        () => 0.5,
    };
    let x = (size[0] - from.width() * by) * part("xMin", "xMax");
    let y = (size[1] - from.height() * by) * part("YMin", "YMax");
    to(x, y, by, by)
}

pub(super) fn transform(text: &str) -> Affine {
    let mut out = Affine::IDENTITY;
    for one in text.split_inclusive(')') {
        let Some((name, args)) = one
            .trim_start_matches([',', ' ', '\n', '\r', '\t'])
            .split_once('(')
        else {
            continue;
        };
        let turn = |v: f64| v.to_radians();
        out *= match (name.trim(), numbers(args).as_slice()) {
            ("matrix", [a, b, c, d, e, f]) => Affine::new([*a, *b, *c, *d, *e, *f]),
            ("translate" | "translateX", [x]) => Affine::translate((*x, 0.0)),
            ("translateY", [y]) => Affine::translate((0.0, *y)),
            ("translate", [x, y]) => Affine::translate((*x, *y)),
            ("scale", [s]) => Affine::scale(*s),
            ("scale", [x, y]) => Affine::scale_non_uniform(*x, *y),
            ("rotate", [a]) => Affine::rotate(turn(*a)),
            ("rotate", [a, x, y]) => Affine::rotate_about(turn(*a), Point::new(*x, *y)),
            ("skewX", [a]) => Affine::new([1.0, 0.0, turn(*a).tan(), 1.0, 0.0, 0.0]),
            ("skewY", [a]) => Affine::new([1.0, turn(*a).tan(), 0.0, 1.0, 0.0, 0.0]),
            _ => Affine::IDENTITY,
        };
    }
    out
}

/// What something is painted with.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Ink {
    None,
    Color(Rgba),
    /// The `id` of a gradient or pattern, and the color where there is none.
    Of(String, Option<Rgba>),
}

/// What an element has from those it is in.
#[derive(Clone, Debug)]
pub(super) struct Style {
    pub fill: Ink,
    pub stroke: Ink,
    pub color: Rgba,
    pub fill_opacity: f64,
    pub stroke_opacity: f64,
    pub line: StrokeStyle,
    pub fill_rule: FillRule,
    pub clip_rule: FillRule,
    pub hidden: bool,
    /// The fill is painted on the stroke.
    pub fill_last: bool,
    pub font: Font,
    /// What percents are of.
    pub view: [f64; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Font {
    /// As CSS lists them.
    pub families: String,
    pub size: f64,
    pub weight: f32,
    pub italic: bool,
    /// Points between letters.
    pub spacing: f64,
    /// `start`, `middle` or `end`.
    pub anchor: String,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            fill: Ink::Color([0.0, 0.0, 0.0, 1.0]),
            stroke: Ink::None,
            color: [0.0, 0.0, 0.0, 1.0],
            fill_opacity: 1.0,
            stroke_opacity: 1.0,
            line: StrokeStyle {
                width: 1.0,
                miter_limit: 4.0,
                ..StrokeStyle::default()
            },
            fill_rule: FillRule::NonZero,
            clip_rule: FillRule::NonZero,
            hidden: false,
            fill_last: false,
            font: Font {
                families: String::new(),
                size: 16.0,
                weight: 400.0,
                italic: false,
                spacing: 0.0,
                anchor: "start".into(),
            },
            view: [0.0; 2],
        }
    }
}

/// What is said of an element: by its attributes, then by the rules for it, then in its `style`.
pub(super) struct Said<'a>(Vec<(&'a str, &'a str)>);

impl<'a> Said<'a> {
    pub fn get(&self, what: &str) -> Option<&'a str> {
        let last = self.0.iter().rev().find(|(name, _)| *name == what);
        last.map(|(_, value)| value.trim())
    }

    fn number(&self, what: &str) -> Option<f64> {
        let text = self.get(what)?;
        let number: f64 = text[..number_end(text)].parse().ok()?;
        Some(if text.ends_with('%') {
            number / 100.0
        } else {
            number
        })
    }

    fn opacity(&self, what: &str) -> Option<f64> {
        self.number(what).map(|v| v.clamp(0.0, 1.0))
    }

    /// The `id` in `url(#id)`.
    fn link(&self, what: &str) -> Option<&'a str> {
        linked(self.get(what)?).map(|(id, _)| id)
    }
}

/// The `id` in `url(#id)`, and what comes after it.
fn linked(text: &str) -> Option<(&str, &str)> {
    let (id, rest) = text.strip_prefix("url(")?.split_once(')')?;
    let id = id.trim().trim_matches(['"', '\'']);
    Some((id.strip_prefix('#')?, rest.trim()))
}

pub(super) struct Svg<'d> {
    rules: Vec<Rule>,
    ids: HashMap<&'d str, Node<'d, 'd>>,
    folder: Option<&'d Path>,
    depth: Cell<usize>,
    count: Cell<usize>,
    unlike: RefCell<Vec<Unlike>>,
    /// What was found for the fonts so far.
    fonts: RefCell<Vec<(Font, Named)>>,
}

/// The PostScript name of a font, and whether it has to be made bold and slanted.
pub(super) type Named = (String, bool, bool);

impl<'d> Svg<'d> {
    pub fn said<'a>(&'a self, node: Node<'a, 'd>) -> Said<'a> {
        let mut all: Vec<(&str, &str)> = Vec::new();
        for attribute in node.attributes().filter(|a| a.namespace().is_none()) {
            all.push((attribute.name(), attribute.value()));
        }
        for rule in self.rules.iter().filter(|rule| rule.is_for(node)) {
            all.extend(rule.says.iter().map(|(n, v)| (n.as_str(), v.as_str())));
        }
        if let Some(own) = node.attribute("style") {
            all.extend(css::declarations(own));
        }
        Said(all)
    }

    pub fn of(&self, id: &str) -> Option<Node<'d, 'd>> {
        self.ids.get(id).copied()
    }

    pub fn font_of(&self, font: &Font) -> Named {
        let same = |f: &Font| {
            (&f.families, f.weight, f.italic) == (&font.families, font.weight, font.italic)
        };
        let mut known = self.fonts.borrow_mut();
        if let Some((_, named)) = known.iter().find(|(f, _)| same(f)) {
            return named.clone();
        }
        let named = texts::find(font);
        known.push((font.clone(), named.clone()));
        named
    }

    pub fn unlike(&self, what: Difference, node: Node<'_, '_>) {
        self.unlike.borrow_mut().push(Unlike::new(what, name(node)));
    }

    /// What `node` has, where what it is in has `from`.
    pub fn style(&self, node: Node<'_, 'd>, from: &Style) -> Style {
        let said = self.said(node);
        let mut new = from.clone();
        let color = |what: &str, current: Rgba| css::color(said.get(what)?, current);
        if let Some(color) = color("color", from.color) {
            new.color = color;
        }
        let ink = |what: &str| -> Option<Ink> {
            let text = said.get(what).filter(|t| *t != "inherit")?;
            if text == "none" {
                return Some(Ink::None);
            }
            Some(match linked(text) {
                Some((id, or)) => Ink::Of(id.to_owned(), css::color(or, new.color)),
                None => Ink::Color(css::color(text, new.color)?),
            })
        };
        let (fill, stroke) = (ink("fill"), ink("stroke"));
        if let Some(size) = said.get("font-size") {
            let named = ["xx-small", "x-small", "small", "medium", "large", "x-large"];
            let named = named.iter().position(|n| *n == size);
            let named = named.map(|i| [9.0, 10.0, 13.0, 16.0, 18.0, 24.0][i]);
            let own = length(size, from.font.size, from.font.size);
            new.font.size = named.or(own).unwrap_or(from.font.size);
        }
        let size = new.font.size;
        let long = |what: &str, whole: f64| length(said.get(what)?, whole, size);
        let [w, h] = from.view;
        let across = (w.hypot(h) / 2f64.sqrt()).max(0.0);
        if let Some(fill) = fill {
            new.fill = fill;
        }
        if let Some(stroke) = stroke {
            new.stroke = stroke;
        }
        if let Some(v) = said.opacity("fill-opacity") {
            new.fill_opacity = v;
        }
        if let Some(v) = said.opacity("stroke-opacity") {
            new.stroke_opacity = v;
        }
        if let Some(v) = long("stroke-width", across) {
            new.line.width = v.max(0.0);
        }
        match said.get("stroke-linecap") {
            Some("butt") => new.line.cap = LineCap::Butt,
            Some("round") => new.line.cap = LineCap::Round,
            Some("square") => new.line.cap = LineCap::Projecting,
            _ => {}
        }
        match said.get("stroke-linejoin") {
            Some("miter" | "miter-clip" | "arcs") => new.line.join = LineJoin::Miter,
            Some("round") => new.line.join = LineJoin::Round,
            Some("bevel") => new.line.join = LineJoin::Bevel,
            _ => {}
        }
        if let Some(v) = said.number("stroke-miterlimit") {
            new.line.miter_limit = v.max(1.0);
        }
        if let Some(text) = said.get("stroke-dasharray") {
            let parts = text.split([',', ' ']).filter(|p| !p.is_empty());
            let mut all: Vec<f64> = parts.filter_map(|p| length(p, across, size)).collect();
            if all.iter().any(|v| *v < 0.0) || all.iter().sum::<f64>() <= 0.0 {
                all.clear();
            }
            // (Of an odd number of them it is all twice, with dashes and gaps changed over.)
            if all.len() % 2 == 1 {
                all.extend_from_within(..);
            }
            new.line.dashes = all;
        }
        if let Some(v) = long("stroke-dashoffset", across) {
            new.line.dash_offset = v;
        }
        for (what, rule) in [
            ("fill-rule", &mut new.fill_rule),
            ("clip-rule", &mut new.clip_rule),
        ] {
            match said.get(what) {
                Some("evenodd") => *rule = FillRule::EvenOdd,
                Some("nonzero") => *rule = FillRule::NonZero,
                _ => {}
            }
        }
        match said.get("visibility") {
            Some("hidden" | "collapse") => new.hidden = true,
            Some("visible") => new.hidden = false,
            _ => {}
        }
        if let Some(order) = said.get("paint-order") {
            new.fill_last = order.starts_with("stroke");
        }
        self.font(&said, &mut new.font);
        new
    }

    fn font(&self, said: &Said<'_>, font: &mut Font) {
        if let Some(families) = said.get("font-family") {
            font.families = families.to_owned();
        }
        match said.get("font-weight") {
            Some("normal") => font.weight = 400.0,
            Some("bold") => font.weight = 700.0,
            Some("bolder") => font.weight = (font.weight + 300.0).min(900.0),
            Some("lighter") => font.weight = (font.weight - 300.0).max(100.0),
            Some(number) => font.weight = number.parse().unwrap_or(font.weight),
            None => {}
        }
        match said.get("font-style") {
            Some("normal") => font.italic = false,
            Some(style) if style.starts_with("italic") || style.starts_with("oblique") => {
                font.italic = true;
            }
            _ => {}
        }
        match said.get("letter-spacing") {
            Some("normal") => font.spacing = 0.0,
            Some(text) => {
                font.spacing = length(text, 0.0, font.size).unwrap_or(font.spacing);
            }
            None => {}
        }
        if let Some(anchor) = said.get("text-anchor") {
            font.anchor = anchor.to_owned();
        }
    }

    /// The layers of the page: those a program marked as such, or one with all of it.
    fn layers(&self, root: Node<'d, 'd>, to: Affine, style: &Style, name: &str) -> Vec<AiLayer> {
        let mut out: Vec<AiLayer> = Vec::new();
        // (What is before or between them.)
        let mut loose: Vec<AiItem> = Vec::new();
        let put = |loose: &mut Vec<AiItem>, out: &mut Vec<AiLayer>| {
            if !loose.is_empty() {
                let mut layer = AiLayer::new(name);
                layer.items = std::mem::take(loose);
                layer.items.reverse();
                out.push(layer);
            }
        };
        for node in root.children().filter(Node::is_element) {
            if !is_layer(node) {
                self.element(node, to, style, &mut loose);
                continue;
            }
            put(&mut loose, &mut out);
            let mut items = Vec::new();
            self.element(node, to, style, &mut items);
            let mut layer = AiLayer::new(self::name(node).unwrap_or_default());
            layer.items = items;
            layer.locked = node.attributes().any(|a| a.name() == "insensitive");
            // Its group is the layer itself, if nothing is done to that.
            if let [AiItem::Group(group)] = layer.items.as_mut_slice()
                && is_plain(group)
            {
                layer.visible = !group.hidden;
                layer.items = std::mem::take(&mut group.items);
            }
            out.push(layer);
        }
        put(&mut loose, &mut out);
        out.reverse();
        out
    }

    /// Adds what `node` shows to `out`, which has what is lowest first.
    fn element(&self, node: Node<'_, 'd>, to: Affine, style: &Style, out: &mut Vec<AiItem>) {
        if !node.is_element() || self.count.get() > MOST || self.depth.get() > DEEPEST {
            return;
        }
        self.count.set(self.count.get() + 1);
        self.depth.set(self.depth.get() + 1);
        if let Some(item) = self.shown(node, to, style) {
            out.push(item);
        }
        self.depth.set(self.depth.get() - 1);
    }

    fn shown(&self, node: Node<'_, 'd>, to: Affine, style: &Style) -> Option<AiItem> {
        let tag = node.tag_name().name();
        let known = matches!(
            tag,
            "g" | "a" | "switch" | "svg" | "use" | "text" | "image" | "path" | "rect" | "circle"
        );
        if !known && !matches!(tag, "ellipse" | "line" | "polyline" | "polygon") {
            return None;
        }
        let said = self.said(node);
        let style = self.style(node, style);
        let to = to * said.get("transform").map_or(Affine::IDENTITY, transform);
        if !to.determinant().is_finite() || to.determinant() == 0.0 {
            return None;
        }
        let mut item = match tag {
            "g" | "a" | "switch" | "svg" => self.group(node, to, &style)?,
            "use" => self.used(node, to, &style)?,
            "text" => texts::read(self, node, to, &style)?,
            "image" => self.image(node, &said, to, &style)?,
            _ => {
                let path = shape(node, &style)?;
                self.painted(node, &path, to, &style)?
            }
        };
        set_name(&mut item, name(node));
        if said.get("display") == Some("none") {
            set_hidden(&mut item);
        }
        let area = || area_of(node, &style);
        let mut whole = AiGroup::new(None);
        whole.opacity = said.opacity("opacity").unwrap_or(1.0);
        whole.blend = said.get("mix-blend-mode").map_or(BlendMode::Normal, blend);
        whole.isolated = said.get("isolation") == Some("isolate");
        if let Some(id) = said.link("clip-path") {
            let mut clips = self.clips(id, to, &style, &area, 0);
            if !clips.is_empty() {
                whole.clip = Some(clips.remove(0));
            }
            whole.clips = clips;
        }
        if let Some(id) = said.link("mask") {
            whole.mask = self.mask(id, to, &style, &area);
        }
        if let Some(id) = said.link("filter") {
            whole.effects = self.effects(id, to, node);
        }
        Some(with(item, whole))
    }

    fn group(&self, node: Node<'_, 'd>, to: Affine, style: &Style) -> Option<AiItem> {
        let (mut to, mut style) = (to, style.clone());
        if is(node, "svg") {
            let at = |what: &str, i: usize| {
                let text = node.attribute(what)?;
                length(text, style.view[i], style.font.size)
            };
            let size = [
                at("width", 0).unwrap_or(style.view[0]),
                at("height", 1).unwrap_or(style.view[1]),
            ];
            let corner = (at("x", 0).unwrap_or(0.0), at("y", 1).unwrap_or(0.0));
            to = to * Affine::translate(corner) * seen_in(node, view_box(node), size);
            style.view = view_of(node, size);
        }
        self.contents(node, to, &style)
    }

    /// What is in `node` as a group.
    fn contents(&self, node: Node<'_, 'd>, to: Affine, style: &Style) -> Option<AiItem> {
        let mut group = AiGroup::new(None);
        for child in node.children() {
            self.element(child, to, style, &mut group.items);
            // (Of these it is the first one that can be shown.)
            if is(node, "switch") && !group.items.is_empty() {
                break;
            }
        }
        group.items.reverse();
        (!group.items.is_empty()).then_some(AiItem::Group(group))
    }

    fn used(&self, node: Node<'_, 'd>, to: Affine, style: &Style) -> Option<AiItem> {
        let of = *self.ids.get(href(node)?.strip_prefix('#')?)?;
        let at = |what: &str, i: usize| {
            let text = node.attribute(what)?;
            length(text, style.view[i], style.font.size)
        };
        let to = to * Affine::translate((at("x", 0).unwrap_or(0.0), at("y", 1).unwrap_or(0.0)));
        if !is(of, "symbol") {
            let mut out = Vec::new();
            self.element(of, to, style, &mut out);
            return out.pop();
        }
        if self.depth.get() > DEEPEST {
            return None;
        }
        let size = [
            at("width", 0).unwrap_or(style.view[0]),
            at("height", 1).unwrap_or(style.view[1]),
        ];
        let mut style = self.style(of, style);
        style.view = view_of(of, size);
        let to = to * seen_in(of, view_box(of), size);
        self.depth.set(self.depth.get() + 1);
        let item = self.contents(of, to, &style);
        self.depth.set(self.depth.get() - 1);
        item
    }

    /// `path`, in the coordinates of `node`, with its fill and its stroke. `None`: nothing of it is
    /// ever seen.
    fn painted(
        &self,
        node: Node<'_, 'd>,
        path: &BezPath,
        to: Affine,
        style: &Style,
    ) -> Option<AiItem> {
        let mut out: Vec<AiItem> = Vec::new();
        let mut new = AiPath::new(from_bez_path(&(to * path)));
        new.hidden = style.hidden;
        let area = path.bounding_box();
        let paint = |kind: PaintKind, brush: Brush, opacity: f64| Paint {
            kind,
            brush,
            opacity,
            blend: BlendMode::Normal,
            composite: Composite::Below,
        };
        let own = |of: &Ink| self.brush(of, area, to, style.view);
        // (Below first.)
        let order = match style.fill_last {
            true => [true, false],
            false => [false, true],
        };
        for stroke in order {
            let (ink, opacity) = match stroke {
                true => (&style.stroke, style.stroke_opacity),
                false => (&style.fill, style.fill_opacity),
            };
            if stroke && style.line.width <= 0.0 {
                continue;
            }
            let mut on = new.subpaths.clone();
            let mut kind = PaintKind::Fill(style.fill_rule);
            if stroke {
                kind = match stroked(path, &style.line, to) {
                    Stroked::Line(line) => PaintKind::Stroke(line),
                    Stroked::Outline(outline) => {
                        on = outline;
                        PaintKind::Fill(FillRule::NonZero)
                    }
                };
            }
            let laid = match ink {
                Ink::Of(id, _) => self.tile(id, area, to, style),
                _ => None,
            };
            if let Some(mut image) = laid {
                let mut within = AiPath::new(on);
                within.paints.push(paint(kind, Brush::Solid([1.0; 4]), 1.0));
                image.opacity = opacity;
                image.hidden = style.hidden;
                let back = image.to_board.inverse();
                within
                    .subpaths
                    .iter_mut()
                    .for_each(|p| crate::flat::place(p, back));
                if let Some(tile) = &mut image.tile {
                    Arc::make_mut(tile).within = vec![AiItem::Path(within)];
                }
                out.push(AiItem::Image(image));
                continue;
            }
            let Some(brush) = own(ink) else {
                continue;
            };
            let paint = paint(kind, brush, opacity);
            if on == new.subpaths {
                new.paints.insert(0, paint);
            } else {
                let mut outline = AiPath::new(on);
                outline.hidden = style.hidden;
                out.push(AiItem::Path(outline.with_paint(paint)));
            }
        }
        // A path that paints nothing is none, but for one somebody gave a name.
        if !new.paints.is_empty() || out.is_empty() && name(node).is_some() {
            out.insert(0, AiItem::Path(new));
        }
        match out.len() {
            0 | 1 => out.pop(),
            _ => {
                let mut group = AiGroup::new(None);
                out.reverse();
                group.items = out;
                Some(AiItem::Group(group))
            }
        }
    }

    /// `area`: what is painted, without its stroke. `None`: nothing is painted.
    pub fn brush(&self, ink: &Ink, area: Rect, to: Affine, view: [f64; 2]) -> Option<Brush> {
        match ink {
            Ink::None => None,
            Ink::Color(color) => Some(Brush::Solid(*color)),
            Ink::Of(id, or) => {
                let gradient = self.gradient(id, area, to, view);
                gradient.or_else(|| or.map(Brush::Solid))
            }
        }
    }

    /// `node` and those it goes by, one after the other.
    fn chain(&self, node: Node<'d, 'd>) -> Vec<Node<'d, 'd>> {
        let mut all = vec![node];
        let mut at = node;
        while let Some(next) = href(at).and_then(|h| self.ids.get(h.strip_prefix('#')?)) {
            if all.contains(next) || all.len() > DEEPEST {
                break;
            }
            all.push(*next);
            at = *next;
        }
        all
    }

    fn gradient(&self, id: &str, area: Rect, to: Affine, view: [f64; 2]) -> Option<Brush> {
        let node = *self.ids.get(id)?;
        let radial = match node.tag_name().name() {
            "linearGradient" => false,
            "radialGradient" => true,
            _ => return None,
        };
        let chain = self.chain(node);
        let attribute = |what: &str| chain.iter().find_map(|n| n.attribute(what));
        let own = chain.iter().find(|n| n.children().any(|c| is(c, "stop")))?;
        let mut stops: Vec<GradientStop> = Vec::new();
        for stop in own.children().filter(|n| is(*n, "stop")) {
            let said = self.said(stop);
            let current = said
                .get("color")
                .and_then(|c| css::color(c, [0.0, 0.0, 0.0, 1.0]));
            let current = current.unwrap_or([0.0, 0.0, 0.0, 1.0]);
            let color = said.get("stop-color").and_then(|c| css::color(c, current));
            let mut color = color.unwrap_or([0.0, 0.0, 0.0, 1.0]);
            color[3] *= said.opacity("stop-opacity").unwrap_or(1.0) as f32;
            let offset = said.number("offset").unwrap_or(0.0).clamp(0.0, 1.0) as f32;
            let last = stops.last().map_or(0.0, |s| s.offset);
            stops.push(GradientStop {
                offset: offset.max(last),
                color,
            });
        }
        let last = stops.last()?.color;
        let boxed = attribute("gradientUnits") != Some("userSpaceOnUse");
        if stops.len() == 1 || boxed && (area.width() <= 0.0 || area.height() <= 0.0) {
            return Some(Brush::Solid(last));
        }
        let view = if boxed { [1.0; 2] } else { view };
        let across = view[0].hypot(view[1]) / 2f64.sqrt();
        let number = |what: &str, or: &str, whole: f64| {
            length(attribute(what).unwrap_or(or), whole, 16.0).unwrap_or(0.0)
        };
        let mut place = to;
        if boxed {
            place = place * onto(area);
        }
        if let Some(own) = attribute("gradientTransform") {
            place *= transform(own);
        }
        if attribute("spreadMethod").is_some_and(|m| m != "pad") {
            self.unlike(Difference::Gradient, node);
        }
        if radial {
            let circle = [
                number("cx", "50%", view[0]),
                number("cy", "50%", view[1]),
                number("r", "50%", across),
            ];
            let focus = Point::new(
                attribute("fx").map_or(circle[0], |_| number("fx", "50%", view[0])),
                attribute("fy").map_or(circle[1], |_| number("fy", "50%", view[1])),
            );
            if circle[2] <= 0.0 {
                return Some(Brush::Solid(last));
            }
            let new = crate::pdf::content::radial(place, circle, focus, stops)?;
            return Some(Brush::Gradient(new));
        }
        let start = Point::new(number("x1", "0%", view[0]), number("y1", "0%", view[1]));
        let end = Point::new(number("x2", "100%", view[0]), number("y2", "0%", view[1]));
        if start == end {
            return Some(Brush::Solid(last));
        }
        let mut new = Gradient {
            kind: GradientKind::Linear,
            start,
            end,
            stops,
            transform: Affine::IDENTITY,
        };
        place_gradient(&mut new, place);
        Some(Brush::Gradient(new))
    }

    /// What is painted with the pattern `id`: a picture of `area`, whose piece is drawn later.
    fn tile(&self, id: &str, area: Rect, to: Affine, style: &Style) -> Option<AiImage> {
        let node = *self.ids.get(id).filter(|n| is(**n, "pattern"))?;
        let chain = self.chain(node);
        let attribute = |what: &str| chain.iter().find_map(|n| n.attribute(what));
        let own = chain
            .iter()
            .find(|n| n.children().any(|c| c.is_element()))?;
        let boxed = attribute("patternUnits") != Some("userSpaceOnUse");
        let view = if boxed { [1.0; 2] } else { style.view };
        let number = |what: &str, i: usize| {
            length(attribute(what).unwrap_or("0"), view[i], 16.0).unwrap_or(0.0)
        };
        let mut piece = Rect::from_origin_size(
            (number("x", 0), number("y", 1)),
            (number("width", 0), number("height", 1)),
        );
        if boxed {
            piece = onto(area).transform_rect_bbox(piece);
        }
        let known = area.width() > 0.0 && area.height() > 0.0;
        if !known || piece.width() <= 0.0 || piece.height() <= 0.0 {
            return None;
        }
        let place = to * attribute("patternTransform").map_or(Affine::IDENTITY, transform);
        // As many pixels as it has points on the page, and whole ones.
        let [a, b, c, d, ..] = place.as_coeffs();
        let pixels = [piece.width() * a.hypot(b), piece.height() * c.hypot(d)];
        let pixels = pixels.map(|v| v.round().clamp(1.0, LARGEST));
        let to_pixels =
            Affine::scale_non_uniform(pixels[0] / piece.width(), pixels[1] / piece.height())
                * Affine::translate((-piece.x0, -piece.y0));
        let seen = own.attribute("viewBox").is_some();
        let inner = if seen {
            let size = [piece.width(), piece.height()];
            Affine::translate((piece.x0, piece.y0)) * seen_in(*own, view_box(*own), size)
        } else if attribute("patternContentUnits") == Some("objectBoundingBox") {
            onto(area)
        } else {
            // (From the corner of the piece on where that is said, too.)
            Affine::IDENTITY
        };
        if self.depth.get() > DEEPEST {
            return None;
        }
        self.depth.set(self.depth.get() + 1);
        let from = self.style(
            *own,
            &Style {
                view: style.view,
                ..Style::default()
            },
        );
        let items = self.contents(*own, to_pixels * inner, &from);
        self.depth.set(self.depth.get() - 1);
        let AiItem::Group(group) = items? else {
            return None;
        };
        // The picture: what is painted, and what a stroke is wider.
        let wide = style.line.width.max(0.0) * style.line.miter_limit.clamp(1.0, 4.0);
        let page = to.transform_rect_bbox(area.inflate(wide, wide));
        let size = [page.width(), page.height()].map(|v| v.ceil().clamp(1.0, 16384.0) as u32);
        let to_board = Affine::translate((page.x0, page.y0));
        let image = AiImage {
            name: None,
            size,
            pixels: None,
            file: None,
            to_board,
            opacity: 1.0,
            blend: BlendMode::Normal,
            hidden: false,
            clips: Vec::new(),
            tile: Some(Arc::new(AiTile {
                size: pixels.map(|v| v as u32),
                items: group.items,
                to_image: to_board.inverse() * place * to_pixels.inverse(),
                within: Vec::new(),
            })),
            blends: false,
        };
        Some(image)
    }

    /// The clipping paths of the clipPath `id`, its own first.
    fn clips(
        &self,
        id: &str,
        to: Affine,
        style: &Style,
        area: &dyn Fn() -> Option<Rect>,
        depth: usize,
    ) -> Vec<Vec<bae_model::BezierPath>> {
        let Some(node) = self.ids.get(id).copied().filter(|n| is(*n, "clipPath")) else {
            return Vec::new();
        };
        let said = self.said(node);
        let mut own = to * said.get("transform").map_or(Affine::IDENTITY, transform);
        if node.attribute("clipPathUnits") == Some("objectBoundingBox") {
            own = own * onto(area().unwrap_or_default());
        }
        let first = self.style(
            node,
            &Style {
                view: style.view,
                ..Style::default()
            },
        );
        let mut all = BezPath::new();
        let mut even_odd = false;
        for child in node.children().filter(Node::is_element) {
            let mut at = child;
            let mut place = own;
            let mut style = self.style(at, &first);
            let turned = |node: Node<'_, 'd>| {
                let text = self.said(node).get("transform").map(transform);
                text.unwrap_or(Affine::IDENTITY)
            };
            place *= turned(at);
            if is(at, "use") {
                let number = |what: &str| {
                    let text = at.attribute(what)?;
                    length(text, 0.0, 16.0)
                };
                let by = (number("x").unwrap_or(0.0), number("y").unwrap_or(0.0));
                let of = href(at).and_then(|h| self.ids.get(h.strip_prefix('#')?));
                let Some(of) = of else { continue };
                at = *of;
                place = place * Affine::translate(by) * turned(at);
                style = self.style(at, &style);
            }
            if style.hidden || self.said(at).get("display") == Some("none") {
                continue;
            }
            even_odd |= style.clip_rule == FillRule::EvenOdd;
            if is(at, "text") {
                let texts = texts::read(self, at, place, &style);
                texts.iter().for_each(|t| texts::outlines(t, &mut all));
            } else if let Some(path) = shape(at, &style) {
                all.extend((place * path).elements().iter().copied());
            }
        }
        let mut paths = from_bez_path(&all);
        if even_odd {
            crate::clip::nonzero(&mut paths);
        }
        // (With nothing in it nothing is seen.)
        if paths.is_empty() {
            paths.push(bae_model::BezierPath {
                vertices: vec![[-1e6; 2]],
                in_tangents: vec![[0.0; 2]],
                out_tangents: vec![[0.0; 2]],
                closed: true,
                feather: Vec::new(),
            });
        }
        let mut out = vec![paths];
        if let Some(id) = said.link("clip-path").filter(|_| depth < DEEPEST) {
            out.extend(self.clips(id, to, style, area, depth + 1));
        }
        out
    }

    fn mask(
        &self,
        id: &str,
        to: Affine,
        style: &Style,
        area: &dyn Fn() -> Option<Rect>,
    ) -> Option<Box<AiMask>> {
        let node = self.ids.get(id).copied().filter(|n| is(*n, "mask"))?;
        if self.depth.get() > DEEPEST {
            return None;
        }
        let said = self.said(node);
        let mut own = to;
        if node.attribute("maskContentUnits") == Some("objectBoundingBox") {
            own = own * onto(area().unwrap_or_default());
        }
        self.depth.set(self.depth.get() + 1);
        let first = self.style(
            node,
            &Style {
                view: style.view,
                ..Style::default()
            },
        );
        let items = self.contents(node, own, &first);
        self.depth.set(self.depth.get() - 1);
        let mut items = match items {
            Some(AiItem::Group(group)) => group.items,
            _ => Vec::new(),
        };
        let kind = said.get("mask-type").or(said.get("mask-mode"));
        if kind == Some("alpha") {
            items.iter_mut().for_each(crate::comp::whiten);
        }
        Some(Box::new(AiMask {
            inverted: false,
            items,
        }))
    }

    /// The shadows and the blur that a filter makes, as far as they are nothing else.
    fn effects(&self, id: &str, to: Affine, on: Node<'_, '_>) -> Vec<AiEffect> {
        let Some(node) = self.ids.get(id).copied().filter(|n| is(*n, "filter")) else {
            return Vec::new();
        };
        let larger = to.determinant().abs().sqrt();
        let [a, b, c, d, ..] = to.as_coeffs();
        let way = |x: f64, y: f64| [a * x + c * y, b * x + d * y];
        let mut out = Vec::new();
        // What was done to the shape since the last whole shadow.
        let (mut by, mut blur, mut color) = ([0.0; 2], 0.0, None);
        let (mut other, mut inner) = (false, false);
        let light = |[r, g, b, a]: Rgba| AiLight {
            color: [r, g, b],
            opacity: f64::from(a),
            blend: BlendMode::Normal,
        };
        for step in node.children().filter(Node::is_element) {
            let said = self.said(step);
            let number = |what: &str| {
                let all = numbers(step.attribute(what).unwrap_or_default());
                all.first().copied().unwrap_or(0.0)
            };
            let flood = || {
                let color = said.get("flood-color").unwrap_or("black");
                let mut color = css::color(color, [0.0, 0.0, 0.0, 1.0])?;
                color[3] *= said.opacity("flood-opacity").unwrap_or(1.0) as f32;
                Some(color)
            };
            match step.tag_name().name() {
                "feDropShadow" => {
                    let number = |what: &str, or: f64| match step.attribute(what) {
                        Some(_) => number(what),
                        None => or,
                    };
                    out.push(AiEffect::Shadow {
                        offset: way(number("dx", 2.0), number("dy", 2.0)),
                        blur: number("stdDeviation", 2.0) * larger,
                        light: light(flood().unwrap_or([0.0, 0.0, 0.0, 1.0])),
                    });
                }
                "feOffset" => by = [number("dx"), number("dy")],
                "feGaussianBlur" => blur = number("stdDeviation"),
                "feFlood" => {
                    // (Figma begins with a clear one, which is nothing.)
                    color = flood().filter(|c| c[3] > 0.0);
                }
                "feColorMatrix" => {
                    let all = numbers(step.attribute("values").unwrap_or_default());
                    let plain = step.attribute("type").is_none_or(|t| t == "matrix");
                    let moved = by != [0.0; 2] || blur > 0.0;
                    if let ([.., alpha, _], 20, true) = (all.as_slice(), all.len(), plain && moved)
                    {
                        let of = [all[4], all[9], all[14], *alpha].map(|v| v as f32);
                        color = Some(of);
                    }
                }
                "feBlend" | "feMerge" => {
                    let color = color.take().unwrap_or([0.0, 0.0, 0.0, 1.0]);
                    if std::mem::take(&mut inner) {
                        other = true;
                        (by, blur) = ([0.0; 2], 0.0);
                    } else if by != [0.0; 2] || blur > 0.0 {
                        out.push(AiEffect::Shadow {
                            offset: way(by[0], by[1]),
                            blur: blur * larger,
                            light: light(color),
                        });
                        (by, blur) = ([0.0; 2], 0.0);
                    }
                }
                // (What is taken away is a shadow inside.)
                "feComposite" => inner |= step.attribute("operator") == Some("arithmetic"),
                "feComponentTransfer" => {}
                _ => other = true,
            }
        }
        if out.is_empty() && blur > 0.0 && by == [0.0; 2] {
            out.push(AiEffect::Blur {
                blur: blur * larger,
            });
        }
        if other || out.is_empty() {
            self.unlike(Difference::Effect, on);
        }
        out
    }

    fn image(
        &self,
        node: Node<'_, 'd>,
        said: &Said<'_>,
        to: Affine,
        style: &Style,
    ) -> Option<AiItem> {
        let link = href(node)?;
        let (size, pixels, file) = match link.strip_prefix("data:") {
            Some(data) => {
                let (kind, data) = data.split_once(',')?;
                let bytes = match kind.ends_with(";base64") {
                    true => unpacked(data),
                    false => return None,
                };
                let (size, pixels) = crate::place::decoded(&bytes)?;
                (size, Some(Arc::new(pixels)), None)
            }
            None => {
                let plain = link.strip_prefix("file://").unwrap_or(link);
                if plain.contains("://") {
                    self.unlike(Difference::Image, node);
                    return None;
                }
                let file = self.folder.unwrap_or(Path::new("")).join(plain);
                let Some(found) = crate::place::look(&file) else {
                    self.unlike(Difference::Image, node);
                    return None;
                };
                (found.size, None, Some(file))
            }
        };
        let own = size.map(f64::from);
        let at = |what: &str, i: usize| length(said.get(what)?, style.view[i], style.font.size);
        let (w, h) = match (at("width", 0), at("height", 1)) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, w * own[1] / own[0]),
            (None, Some(h)) => (h * own[0] / own[1], h),
            (None, None) => (own[0], own[1]),
        };
        if w <= 0.0 || h <= 0.0 || own.contains(&0.0) {
            return None;
        }
        let corner = Affine::translate((at("x", 0).unwrap_or(0.0), at("y", 1).unwrap_or(0.0)));
        let how = node.attribute("preserveAspectRatio").unwrap_or_default();
        let fit = fitted(Rect::new(0.0, 0.0, own[0], own[1]), [w, h], how);
        let mut clips = Vec::new();
        if how.contains("slice") {
            let frame = Rect::new(0.0, 0.0, w, h).to_path(0.1);
            clips.push(from_bez_path(&(to * corner * frame)));
        }
        Some(AiItem::Image(AiImage {
            name: None,
            size,
            pixels,
            file,
            to_board: to * corner * fit,
            opacity: 1.0,
            blend: BlendMode::Normal,
            hidden: style.hidden,
            clips,
            tile: None,
            blends: false,
        }))
    }
}

/// From a square of one to `area`.
fn onto(area: Rect) -> Affine {
    Affine::translate((area.x0, area.y0)) * Affine::scale_non_uniform(area.width(), area.height())
}

pub(super) fn href<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    let all = node.attributes().filter(|a| a.name() == "href");
    // (That of SVG 2 before that of XLink.)
    let one = all.min_by_key(|a| a.namespace().is_some())?;
    Some(one.value().trim())
}

fn is_layer(node: Node<'_, '_>) -> bool {
    let marked = |a: roxmltree::Attribute<'_, '_>| {
        a.namespace().is_some()
            && matches!(
                (a.name(), a.value()),
                ("layer", "yes") | ("groupmode", "layer")
            )
    };
    is(node, "g") && node.attributes().any(marked)
}

/// What somebody called it. `None`: a program numbered it.
pub(super) fn name(node: Node<'_, '_>) -> Option<String> {
    let label = node
        .attributes()
        .find(|a| a.name() == "label" && a.namespace().is_some())
        .map(|a| a.value());
    let said = label.or(node.attribute("data-name"));
    if let Some(said) = said.filter(|s| !s.trim().is_empty()) {
        return Some(said.to_owned());
    }
    let id = node.attribute("id")?;
    let begin = id.trim_end_matches(|c: char| c.is_ascii_digit() || "_-.".contains(c));
    let own = begin.to_ascii_lowercase();
    let tag = node.tag_name().name().to_ascii_lowercase();
    let numbered = own == tag || ["svgid", "xmlid", "path", "g", "id", ""].contains(&&*own);
    (!numbered).then(|| decoded_id(id))
}

/// Illustrator writes `_x20_` where an id cannot have the character.
fn decoded_id(id: &str) -> String {
    let mut out = String::with_capacity(id.len());
    let mut rest = id;
    while let Some(at) = rest.find("_x") {
        let code = rest[at + 2..].split_once('_');
        let known = code.and_then(|(hex, after)| {
            let c = char::from_u32(u32::from_str_radix(hex, 16).ok()?)?;
            Some((c, after))
        });
        match known {
            Some((c, after)) => {
                out.push_str(&rest[..at]);
                out.push(c);
                rest = after;
            }
            None => {
                out.push_str(&rest[..at + 2]);
                rest = &rest[at + 2..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn blend(name: &str) -> BlendMode {
    let all = bae_draw::effects::BLENDS;
    let same = all.into_iter().find(|b| super::mode(*b) == name);
    same.unwrap_or(BlendMode::Normal)
}

/// `item` with what is done to all of it.
fn with(mut item: AiItem, mut whole: AiGroup) -> AiItem {
    let plain = whole.clip.is_none()
        && whole.clips.is_empty()
        && !whole.isolated
        && whole.effects.is_empty()
        && whole.mask.is_none();
    if plain {
        let (opacity, blend) = match &mut item {
            AiItem::Group(g) => (&mut g.opacity, &mut g.blend),
            AiItem::Path(p) => (&mut p.opacity, &mut p.blend),
            AiItem::Text(t) => (&mut t.opacity, &mut t.blend),
            AiItem::Image(i) => (&mut i.opacity, &mut i.blend),
        };
        *opacity *= whole.opacity;
        if whole.blend != BlendMode::Normal {
            *blend = whole.blend;
        }
        return item;
    }
    // A group has it itself where it has nothing of the kind yet.
    if let AiItem::Group(group) = &mut item
        && is_plain(group)
    {
        whole.items = std::mem::take(&mut group.items);
        (whole.name, whole.hidden) = (group.name.take(), group.hidden);
        return AiItem::Group(whole);
    }
    whole.name = item.name().map(str::to_owned);
    set_name(&mut item, None);
    whole.items = vec![item];
    AiItem::Group(whole)
}

/// Whether nothing is done to all of what is in it.
fn is_plain(group: &AiGroup) -> bool {
    (group.opacity, group.blend, group.isolated) == (1.0, BlendMode::Normal, false)
        && group.clip.is_none()
        && group.clips.is_empty()
        && group.effects.is_empty()
        && group.mask.is_none()
}

fn set_name(item: &mut AiItem, name: Option<String>) {
    match item {
        AiItem::Group(g) => g.name = name,
        AiItem::Path(p) => p.name = name,
        AiItem::Text(t) => t.name = name,
        AiItem::Image(i) => i.name = name,
    }
}

fn set_hidden(item: &mut AiItem) {
    match item {
        AiItem::Group(g) => g.hidden = true,
        AiItem::Path(p) => p.hidden = true,
        AiItem::Text(t) => t.hidden = true,
        AiItem::Image(i) => i.hidden = true,
    }
}

/// The outline of a shape in its own coordinates. `None`: there is nothing of it.
pub(super) fn shape(node: Node<'_, '_>, style: &Style) -> Option<BezPath> {
    let [w, h] = style.view;
    let across = w.hypot(h) / 2f64.sqrt();
    let number = |what: &str, whole: f64| length(node.attribute(what)?, whole, style.font.size);
    let or = |what: &str, whole: f64| number(what, whole).unwrap_or(0.0);
    let path = match node.tag_name().name() {
        "path" => BezPath::from_svg(node.attribute("d")?).ok()?,
        "rect" => {
            let (wide, high) = (or("width", w), or("height", h));
            if wide <= 0.0 || high <= 0.0 {
                return None;
            }
            let (rx, ry) = (number("rx", w), number("ry", h));
            let rx = rx.or(ry).unwrap_or(0.0).clamp(0.0, wide / 2.0);
            let ry = ry.or(number("rx", w)).unwrap_or(0.0).clamp(0.0, high / 2.0);
            rectangle(
                Rect::from_origin_size((or("x", w), or("y", h)), (wide, high)),
                [rx, ry],
            )
        }
        "circle" => {
            let r = or("r", across);
            ellipse(Point::new(or("cx", w), or("cy", h)), [r, r])?
        }
        "ellipse" => {
            let (rx, ry) = (number("rx", w), number("ry", h));
            let radii = [rx.or(ry)?, ry.or(rx)?];
            ellipse(Point::new(or("cx", w), or("cy", h)), radii)?
        }
        "line" => {
            let mut path = BezPath::new();
            path.move_to((or("x1", w), or("y1", h)));
            path.line_to((or("x2", w), or("y2", h)));
            path
        }
        name @ ("polyline" | "polygon") => {
            let numbers = numbers(node.attribute("points")?);
            let mut path = BezPath::new();
            for (i, p) in numbers.as_chunks::<2>().0.iter().enumerate() {
                let p = Point::new(p[0], p[1]);
                if i == 0 {
                    path.move_to(p);
                } else {
                    path.line_to(p);
                }
            }
            if name == "polygon" && !path.elements().is_empty() {
                path.close_path();
            }
            path
        }
        _ => return None,
    };
    (!path.elements().is_empty() && path.is_finite()).then_some(path)
}

/// How far a handle goes that makes a quarter of a circle of one.
const QUARTER: f64 = 0.552_284_749_830_793_6;

fn rectangle(r: Rect, [rx, ry]: [f64; 2]) -> BezPath {
    if rx <= 0.0 || ry <= 0.0 {
        return r.to_path(0.1);
    }
    let (hx, hy) = (rx * (1.0 - QUARTER), ry * (1.0 - QUARTER));
    let mut path = BezPath::new();
    path.move_to((r.x0 + rx, r.y0));
    path.line_to((r.x1 - rx, r.y0));
    path.curve_to((r.x1 - hx, r.y0), (r.x1, r.y0 + hy), (r.x1, r.y0 + ry));
    path.line_to((r.x1, r.y1 - ry));
    path.curve_to((r.x1, r.y1 - hy), (r.x1 - hx, r.y1), (r.x1 - rx, r.y1));
    path.line_to((r.x0 + rx, r.y1));
    path.curve_to((r.x0 + hx, r.y1), (r.x0, r.y1 - hy), (r.x0, r.y1 - ry));
    path.line_to((r.x0, r.y0 + ry));
    path.curve_to((r.x0, r.y0 + hy), (r.x0 + hx, r.y0), (r.x0 + rx, r.y0));
    path.close_path();
    path
}

fn ellipse(middle: Point, [rx, ry]: [f64; 2]) -> Option<BezPath> {
    if rx <= 0.0 || ry <= 0.0 {
        return None;
    }
    let at = |x: f64, y: f64| middle + Vec2::new(x * rx, y * ry);
    let q = QUARTER;
    let mut path = BezPath::new();
    path.move_to(at(1.0, 0.0));
    path.curve_to(at(1.0, q), at(q, 1.0), at(0.0, 1.0));
    path.curve_to(at(-q, 1.0), at(-1.0, q), at(-1.0, 0.0));
    path.curve_to(at(-1.0, -q), at(-q, -1.0), at(0.0, -1.0));
    path.curve_to(at(q, -1.0), at(1.0, -q), at(1.0, 0.0));
    path.close_path();
    Some(path)
}

/// What `node` covers in its own coordinates, with all that is in it, without strokes.
fn area_of(node: Node<'_, '_>, style: &Style) -> Option<Rect> {
    if let Some(path) = shape(node, style) {
        return Some(path.bounding_box());
    }
    let mut all: Option<Rect> = None;
    for child in node.children().filter(Node::is_element) {
        let own = child
            .attribute("transform")
            .map_or(Affine::IDENTITY, transform);
        if let Some(area) = area_of(child, style) {
            let area = own.transform_rect_bbox(area);
            all = Some(all.map_or(area, |a| a.union(area)));
        }
    }
    if let (None, "image" | "use") = (all, node.tag_name().name()) {
        let number =
            |what: &str, i: usize| length(node.attribute(what)?, style.view[i], style.font.size);
        let corner = (number("x", 0).unwrap_or(0.0), number("y", 1).unwrap_or(0.0));
        let size = (number("width", 0)?, number("height", 1)?);
        return Some(Rect::from_origin_size(corner, size));
    }
    all
}

/// Base64, with whatever else is between its letters.
fn unpacked(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut many) = (0u32, 0u32);
    for c in text.bytes() {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => continue,
        };
        bits = bits << 6 | u32::from(value);
        many += 6;
        if many >= 8 {
            many -= 8;
            out.push((bits >> many) as u8);
        }
    }
    out
}
