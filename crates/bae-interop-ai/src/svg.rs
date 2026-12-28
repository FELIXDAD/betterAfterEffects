//! SVG: reads one ([`read`]), and writes one of an artboard: a group for each layer, named after it,
//! in their order; texts that are still texts, or outlines.

mod css;
mod read;
mod texts;

use std::collections::HashMap;
use std::fmt::Write as _;

use bae_model::{BaselineOption, BezierPath, LineOrientation, TextDocument, TextStyle};
use bae_text::TextLayout;
use bae_vector::kurbo::{self, Affine};
use bae_vector::{
    BlendMode, Brush, FillRule, Gradient, GradientKind, LineCap, LineJoin, StrokeStyle,
};

use crate::comp::{Became, Note};
use crate::doc::{AiDocument, AiGroup, AiImage, AiItem, AiMask, AiPath, AiText};
use crate::flat::{self, Look};
use crate::native::{Ids, number};

pub use read::read;

/// The first artboard of `doc` as an SVG.
pub fn write_svg(doc: &AiDocument) -> String {
    let Some(board) = doc.artboards.first() else {
        return String::new();
    };
    let mut svg = Svg::default();
    for layer in board.layers.iter().rev() {
        let id = svg.ids.of(&layer.name);
        let hidden = if layer.visible {
            ""
        } else {
            " display=\"none\""
        };
        // (With this Illustrator makes it a layer; browsers pass over it.)
        svg.line(&format!(
            "<g id=\"{id}\" data-name=\"{}\" i:layer=\"yes\"{hidden}>",
            escaped(&layer.name)
        ));
        svg.items(&layer.items);
        svg.line("</g>");
    }
    let [w, h] = board.size.map(number);
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let _ = write!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" \
         xmlns:i=\"http://ns.adobe.com/AdobeIllustrator/10.0/\" \
         width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">\n<title>{}</title>\n",
        escaped(&doc.name)
    );
    if !svg.defs.is_empty() {
        let _ = write!(out, "<defs>\n{}</defs>\n", svg.defs);
    }
    out.push_str(&svg.out);
    out.push_str("</svg>\n");
    out
}

/// The texts of `doc` that are outlines in its SVG.
pub fn outlined_in_svg(doc: &AiDocument) -> Vec<Note> {
    fn add(items: &[AiItem], layer: &str, out: &mut Vec<Note>) {
        for item in items {
            match item {
                AiItem::Group(g) => add(&g.items, layer, out),
                AiItem::Text(t) if !stays_text(t, &crate::letters::document_of(t)) => {
                    let name = t.name.as_deref().unwrap_or(layer);
                    out.push(Note {
                        layer: name.to_owned(),
                        what: Became::OutlinesInSvg,
                    });
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    let layers = doc.artboards.first().map_or(&[][..], |b| &b.layers);
    layers.iter().for_each(|l| add(&l.items, &l.name, &mut out));
    out
}

/// Whether an SVG has a plain way to say `text`, one that others read: not down the page, nor
/// along something.
fn stays_text(text: &AiText, document: &TextDocument) -> bool {
    document.line_orientation != LineOrientation::Vertical && text.path.is_none()
}

/// `text` between tags or quotes.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            // (What XML has no way to say.)
            c if c.is_control() && c != '\t' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn color(c: &[f32]) -> String {
    let [r, g, b] = [0, 1, 2].map(|i| (c[i].clamp(0.0, 1.0) * 255.0).round() as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn mode(blend: BlendMode) -> &'static str {
    match blend {
        BlendMode::Multiply => "multiply",
        BlendMode::Screen => "screen",
        BlendMode::Overlay => "overlay",
        BlendMode::SoftLight => "soft-light",
        BlendMode::HardLight => "hard-light",
        BlendMode::ColorDodge => "color-dodge",
        BlendMode::ColorBurn => "color-burn",
        BlendMode::Darken => "darken",
        BlendMode::Lighten => "lighten",
        BlendMode::Difference => "difference",
        BlendMode::Exclusion => "exclusion",
        BlendMode::Hue => "hue",
        BlendMode::Saturation => "saturation",
        BlendMode::Color => "color",
        BlendMode::Luminosity => "luminosity",
        _ => "normal",
    }
}

fn matrix(m: Affine) -> String {
    m.as_coeffs().map(number).join(" ")
}

/// The `d` of outlines.
fn data(paths: &[BezierPath]) -> String {
    use kurbo::PathEl;
    let mut out = String::new();
    for path in paths {
        for el in bae_vector::path::to_bez_path(path).elements() {
            let xy = |p: kurbo::Point| format!("{} {}", number(p.x), number(p.y));
            match *el {
                PathEl::MoveTo(p) => out.extend(["M", &xy(p)]),
                PathEl::LineTo(p) => out.extend(["L", &xy(p)]),
                PathEl::QuadTo(a, p) => out.extend(["Q", &xy(a), " ", &xy(p)]),
                PathEl::CurveTo(a, b, p) => {
                    out.extend(["C", &xy(a), " ", &xy(b), " ", &xy(p)]);
                }
                PathEl::ClosePath => out.push('Z'),
            }
        }
    }
    out
}

#[derive(Default)]
struct Svg {
    defs: String,
    out: String,
    ids: Ids,
    /// What is in `defs` already, by what it says without its id.
    known: HashMap<String, String>,
}

impl Svg {
    fn line(&mut self, line: &str) {
        self.out.push_str(line);
        self.out.push('\n');
    }

    /// The attributes that name an object.
    fn named(&mut self, name: Option<&str>) -> String {
        match name.map(str::trim).filter(|n| !n.is_empty()) {
            Some(name) => {
                let id = self.ids.of(name);
                match id == name {
                    true => format!(" id=\"{id}\""),
                    false => format!(" id=\"{id}\" data-name=\"{}\"", escaped(name)),
                }
            }
            None => String::new(),
        }
    }

    /// The id of a definition; `make` says it with an id in it.
    fn define(&mut self, kind: &str, make: impl Fn(&str) -> String) -> String {
        let plain = make("");
        if let Some(id) = self.known.get(&plain) {
            return id.clone();
        }
        let id = self.ids.of(&format!("{kind}-{}", self.known.len() + 1));
        self.defs.push_str(&make(&id));
        self.defs.push('\n');
        self.known.insert(plain, id.clone());
        id
    }

    fn items(&mut self, items: &[AiItem]) {
        for item in items.iter().rev() {
            match item {
                AiItem::Group(g) if !g.hidden => self.group(g),
                AiItem::Path(p) if !p.hidden => self.path(p),
                AiItem::Text(t) if !t.hidden => self.text(t),
                AiItem::Image(i) if !i.hidden => self.image(i),
                _ => {}
            }
        }
    }

    fn clip(&mut self, clip: &[BezierPath]) -> String {
        let d = data(clip);
        self.define("clip", |id| {
            format!("<clipPath id=\"{id}\"><path d=\"{d}\"/></clipPath>")
        })
    }

    fn mask(&mut self, mask: &AiMask) -> String {
        // What is said of it goes to the definitions, which come first.
        let before = std::mem::take(&mut self.out);
        if mask.inverted {
            // (Light all over, less what is light in it.)
            let invert = self.define("invert", |id| {
                format!(
                    "<filter id=\"{id}\" x=\"0\" y=\"0\" width=\"1\" height=\"1\" \
                     color-interpolation-filters=\"sRGB\"><feColorMatrix \
                     values=\"-1 0 0 0 1 0 -1 0 0 1 0 0 -1 0 1 0 0 0 0 1\"/></filter>"
                )
            });
            self.line(&format!("<g filter=\"url(#{invert})\">"));
            self.line("<rect x=\"-10000\" y=\"-10000\" width=\"50000\" height=\"50000\"/>");
            self.items(&mask.items);
            self.line("</g>");
        } else {
            self.items(&mask.items);
        }
        let inside = std::mem::replace(&mut self.out, before);
        self.define("mask", |id| {
            format!(
                "<mask id=\"{id}\" maskUnits=\"userSpaceOnUse\" x=\"-10000\" y=\"-10000\" \
                 width=\"50000\" height=\"50000\" style=\"mask-type:luminance;\
                 color-interpolation:sRGB\">\n{inside}</mask>"
            )
        })
    }

    /// The attributes of how an object is seen.
    fn seen(opacity: f64, blend: BlendMode, isolated: bool) -> String {
        let mut out = String::new();
        if opacity < 1.0 {
            let _ = write!(out, " opacity=\"{}\"", number(opacity));
        }
        match (blend, isolated) {
            (BlendMode::Normal, false) => {}
            (BlendMode::Normal, true) => out.push_str(" style=\"isolation:isolate\""),
            (blend, _) => {
                let _ = write!(out, " style=\"mix-blend-mode:{}\"", mode(blend));
            }
        }
        out
    }

    fn group(&mut self, g: &AiGroup) {
        let mut about = self.named(g.name.as_deref());
        about.push_str(&Self::seen(g.opacity, g.blend, g.isolated));
        if let Some(mask) = &g.mask {
            let _ = write!(about, " mask=\"url(#{})\"", self.mask(mask));
        }
        let clips: Vec<_> = g.clip.iter().chain(&g.clips).collect();
        if let Some(clip) = clips.first() {
            let _ = write!(about, " clip-path=\"url(#{})\"", self.clip(clip));
        }
        self.line(&format!("<g{about}>"));
        for clip in clips.iter().skip(1) {
            let id = self.clip(clip);
            self.line(&format!("<g clip-path=\"url(#{id})\">"));
        }
        self.items(&g.items);
        clips.iter().skip(1).for_each(|_| self.line("</g>"));
        self.line("</g>");
    }

    fn path(&mut self, path: &AiPath) {
        if !path.operators.is_empty() || path.repeater.is_some() {
            self.group(&flat::drawn(path));
            return;
        }
        let parts = flat::parts(path);
        if let [one] = parts.as_slice() {
            let named = self.named(path.name.as_deref());
            self.look(one, &named);
            return;
        }
        let named = self.named(path.name.as_deref());
        let seen = Self::seen(path.opacity, path.blend, false);
        self.line(&format!("<g{named}{seen}>"));
        parts.iter().rev().for_each(|p| self.look(p, ""));
        self.line("</g>");
    }

    fn look(&mut self, look: &Look<'_>, named: &str) {
        let mut about = String::new();
        match &look.fill {
            Some((brush, rule)) => {
                let _ = write!(about, " fill=\"{}\"", self.brush(brush));
                if *rule == FillRule::EvenOdd {
                    about.push_str(" fill-rule=\"evenodd\"");
                }
            }
            None => about.push_str(" fill=\"none\""),
        }
        if let Some((brush, style)) = &look.stroke {
            let _ = write!(about, " stroke=\"{}\"", self.brush(brush));
            about.push_str(&stroke_style(style));
        }
        about.push_str(&Self::seen(look.opacity, look.blend, false));
        let d = data(&look.subpaths);
        self.line(&format!("<path{named} d=\"{d}\"{about}/>"));
    }

    fn brush(&mut self, brush: &Brush) -> String {
        match brush {
            // (How opaque it is, is said of the whole.)
            Brush::Solid(c) => color(c),
            Brush::Gradient(g) => format!("url(#{})", self.gradient(g)),
        }
    }

    fn gradient(&mut self, g: &Gradient) -> String {
        let mut stops = String::new();
        for stop in flat::stops(g) {
            let opacity = match stop.opacity < 1.0 {
                true => format!(" stop-opacity=\"{}\"", number(stop.opacity)),
                false => String::new(),
            };
            let (at, color) = (number(stop.at), color(&stop.color));
            let _ = write!(
                stops,
                "<stop offset=\"{at}\" stop-color=\"{color}\"{opacity}/>"
            );
        }
        let turned = match g.transform == Affine::IDENTITY {
            true => String::new(),
            false => format!(" gradientTransform=\"matrix({})\"", matrix(g.transform)),
        };
        let units = format!("gradientUnits=\"userSpaceOnUse\"{turned}");
        let [x1, y1, x2, y2] = [g.start.x, g.start.y, g.end.x, g.end.y].map(number);
        match g.kind {
            GradientKind::Linear => self.define("linear", |id| {
                format!(
                    "<linearGradient id=\"{id}\" {units} x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" \
                     y2=\"{y2}\">{stops}</linearGradient>"
                )
            }),
            GradientKind::Radial {
                highlight_length,
                highlight_angle,
            } => {
                let to_end = g.end - g.start;
                let turn = Affine::rotate(highlight_angle.to_radians());
                let light = turn * (to_end * (highlight_length / 100.0)).to_point();
                let focus = match highlight_length == 0.0 {
                    true => String::new(),
                    false => {
                        let at = g.start + light.to_vec2();
                        format!(" fx=\"{}\" fy=\"{}\"", number(at.x), number(at.y))
                    }
                };
                let radius = number(to_end.hypot());
                self.define("radial", |id| {
                    format!(
                        "<radialGradient id=\"{id}\" {units} cx=\"{x1}\" cy=\"{y1}\" \
                         r=\"{radius}\"{focus}>{stops}</radialGradient>"
                    )
                })
            }
        }
    }

    fn image(&mut self, image: &AiImage) {
        let Some(file) = image.pixels.as_ref().and_then(|p| png(image.size, p)) else {
            return;
        };
        let about = self.named(image.name.as_deref());
        for clip in &image.clips {
            let id = self.clip(clip);
            self.line(&format!("<g clip-path=\"url(#{id})\">"));
        }
        let [w, h] = image.size;
        let seen = Self::seen(image.opacity, image.blend, false);
        let place = matrix(image.to_board);
        let data = bae_interop_ae::base64(&file);
        self.line(&format!(
            "<image{about}{seen} width=\"{w}\" height=\"{h}\" transform=\"matrix({place})\" \
             xlink:href=\"data:image/png;base64,{data}\"/>"
        ));
        image.clips.iter().for_each(|_| self.line("</g>"));
    }

    fn text(&mut self, text: &AiText) {
        let document = crate::letters::document_of(text);
        if !stays_text(text, &document) {
            self.group(&crate::letters::outlined(text));
            return;
        }
        let layout = crate::letters::with_fonts(|f| bae_text::layout_text(f, &document));
        for clip in &text.clips {
            let id = self.clip(clip);
            self.line(&format!("<g clip-path=\"url(#{id})\">"));
        }
        let about = self.named(text.name.as_deref().or(Some(&text.text)));
        let seen = Self::seen(text.opacity, text.blend, false);
        let place = Affine::translate((text.position[0], text.position[1])) * text.axes();
        let elements = |about: &str, part| {
            let one = |(wide, spans): &([f64; 2], String)| {
                let place = matrix(place * Affine::scale_non_uniform(wide[0], wide[1]));
                let plain = "xml:space=\"preserve\"";
                format!("<text{about} transform=\"matrix({place})\" {plain}>{spans}</text>")
            };
            let all = spans(&document, &layout, part);
            all.iter().map(one).collect::<Vec<_>>().join("\n")
        };
        // A stroke under the letters is a text of its own below them: Illustrator has it on them
        // whatever `paint-order` says.
        let both = |s: &TextStyle| {
            let stroked = s.stroke_color.is_some() && s.stroke_width > 0.0;
            stroked && s.fill_color[3] > 0.0 && !s.stroke_over_fill
        };
        let runs = document.runs.iter().map(|r| &r.style);
        let mut styles = runs.chain([&document.style]);
        let scale = |s: &TextStyle| (s.horizontal_scale, s.vertical_scale);
        let parts = match styles.clone().any(both) {
            true => &[Part::Stroke, Part::Fill][..],
            false => &[Part::Both],
        };
        if parts.len() > 1 || styles.any(|s| scale(s) != scale(&document.style)) {
            self.line(&format!("<g{about}{seen}>"));
            parts.iter().for_each(|p| self.line(&elements("", *p)));
            self.line("</g>");
        } else {
            self.line(&elements(&format!("{about}{seen}"), Part::Both));
        }
        text.clips.iter().for_each(|_| self.line("</g>"));
    }
}

fn stroke_style(style: &StrokeStyle) -> String {
    let mut out = format!(" stroke-width=\"{}\"", number(style.width));
    match style.cap {
        LineCap::Butt => {}
        LineCap::Round => out.push_str(" stroke-linecap=\"round\""),
        LineCap::Projecting => out.push_str(" stroke-linecap=\"square\""),
    }
    match style.join {
        LineJoin::Miter => {
            let limit = number(style.miter_limit.max(1.0));
            let _ = write!(out, " stroke-miterlimit=\"{limit}\"");
        }
        LineJoin::Round => out.push_str(" stroke-linejoin=\"round\""),
        LineJoin::Bevel => out.push_str(" stroke-linejoin=\"bevel\""),
    }
    let dashes = style.effective_dashes().into_iter().map(number);
    let dashes = dashes.collect::<Vec<_>>().join(" ");
    if !dashes.is_empty() {
        let offset = number(style.dash_offset);
        let _ = write!(
            out,
            " stroke-dasharray=\"{dashes}\" stroke-dashoffset=\"{offset}\""
        );
    }
    out
}

/// What of its letters a text shows.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Both,
    Stroke,
    Fill,
}

/// The characters of `document`: a span for each piece of a line in one style, at its place. Those
/// stretched the same way are together, their places in numbers stretched like them.
fn spans(document: &TextDocument, layout: &TextLayout, part: Part) -> Vec<([f64; 2], String)> {
    let characters: Vec<char> = document.text.chars().collect();
    let mut out: Vec<([f64; 2], String)> = Vec::new();
    for line in &layout.lines {
        // Where each piece in one style begins.
        let mut from = line.chars.start;
        while from < line.chars.end {
            let style = |i: usize| document.style_at(layout.chars[i].source.start);
            let first = style(from);
            let same = |i: &usize| style(*i) == first;
            let end = (from..line.chars.end).take_while(same).count() + from;
            let at = &layout.chars[from];
            let pieces = layout.chars[from..end].iter();
            let written: String = pieces
                .flat_map(|c| characters[c.source.clone()].iter())
                .filter(|c| !matches!(c, '\r' | '\n' | '\u{3}'))
                .collect();
            from = end;
            if written.trim().is_empty() {
                continue;
            }
            let part = SpanOf {
                style: first,
                part,
                written: &written,
            };
            let wide = [first.horizontal_scale, first.vertical_scale];
            let wide = wide.map(|v| if v > 0.0 { v / 100.0 } else { 1.0 });
            let span = format!(
                "<tspan x=\"{}\" y=\"{}\"{}>{}</tspan>",
                number(at.origin.x / wide[0]),
                number(at.origin.y / wide[1]),
                part.attributes(),
                escaped(&written)
            );
            match out.iter_mut().find(|(w, _)| *w == wide) {
                Some((_, spans)) => spans.push_str(&span),
                None => out.push((wide, span)),
            }
        }
    }
    out
}

/// What a span shows.
struct SpanOf<'a> {
    style: &'a TextStyle,
    part: Part,
    written: &'a str,
}

impl SpanOf<'_> {
    fn attributes(&self) -> String {
        let SpanOf {
            style,
            part,
            written,
        } = *self;
        // (Raised and lowered letters are smaller, and at their place already.)
        let size = match style.baseline_option {
            BaselineOption::Normal => style.font_size,
            _ => style.font_size * 0.583,
        };
        let mut out = format!(" font-size=\"{}\"", number(size));
        let (family, weight, italic) = family_of(&style.font);
        // Illustrator goes by the name of the font itself, a browser by the family.
        let _ = write!(
            out,
            " font-family=\"'{}', '{}'\"",
            escaped(&style.font),
            escaped(&family)
        );
        // (With a weight Illustrator looks for the family, and takes the Chinese of another place. The
        // first name says it already; the weight is for who does not have that font.)
        let chinese = |c: char| ('\u{2E80}'..='\u{9FFF}').contains(&c);
        if weight != 400 && !written.contains(chinese) {
            let _ = write!(out, " font-weight=\"{weight}\"");
        }
        if italic || style.faux_italic {
            out.push_str(" font-style=\"italic\"");
        }
        match style.fill_color[3] > 0.0 && part != Part::Stroke {
            true => {
                let c = style.fill_color.map(|v| v as f32);
                let _ = write!(out, " fill=\"{}\"", color(&c));
            }
            false => out.push_str(" fill=\"none\""),
        }
        let stroke = style.stroke_color.filter(|_| part != Part::Fill);
        if let Some(c) = stroke.filter(|_| style.stroke_width > 0.0) {
            let c = c.map(|v| v as f32);
            let _ = write!(
                out,
                " stroke=\"{}\" stroke-width=\"{}\"",
                color(&c),
                number(style.stroke_width)
            );
        }
        if style.tracking != 0.0 {
            let by = number(style.tracking / 1000.0 * style.font_size);
            let _ = write!(out, " letter-spacing=\"{by}\"");
        }
        if style.small_caps {
            out.push_str(" font-variant=\"small-caps\"");
        }
        out
    }
}

/// The family of the font with this PostScript name, its weight, and whether it leans.
fn family_of(font: &str) -> (String, u16, bool) {
    match crate::letters::with_fonts(|fonts| fonts.resolve(font)) {
        bae_text::FontMatch::Found(face) => (face.family, face.weight as u16, face.italic),
        bae_text::FontMatch::Missing => {
            let family = font.split_once('-').map_or(font, |(family, _)| family);
            (family.to_owned(), 400, false)
        }
    }
}

fn png([width, height]: [u32; 2], pixels: &[u8]) -> Option<Vec<u8>> {
    if pixels.len() != width as usize * height as usize * 4 {
        return None;
    }
    let mut out = Vec::new();
    let mut png = png::Encoder::new(&mut out, width, height);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    let mut png = png.write_header().ok()?;
    png.write_image_data(pixels).ok()?;
    png.finish().ok()?;
    Some(out)
}
